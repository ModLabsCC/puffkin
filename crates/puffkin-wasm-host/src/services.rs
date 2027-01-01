use std::{
    io,
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::{Arc, LazyLock},
    time::Duration,
};

use hyper::{
    Uri,
    http::uri::{Authority, Scheme},
};
use puffkin_auth::build_client;
use puffkin_config::ServiceConfig;
use puffkin_core::entity::player::bedrock_skin::read_limited;
use puffkin_plugin_runtime::failure_message;
use reqwest::{
    Client, Method, Url,
    header::{
        CONNECTION, CONTENT_LENGTH, EXPECT, HOST, HeaderMap, HeaderName, HeaderValue,
        PROXY_AUTHORIZATION, TE, TRAILER, TRANSFER_ENCODING, UPGRADE,
    },
    redirect::Policy,
};
use tokio::{
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use wasmtime::component::{Accessor, HasSelf, Resource};
use wasmtime_wasi_http::Error as HttpError;

use crate::{
    RequireServer,
    puffkin::plugin::{
        services::{Host, HostWithStore, ServiceError, ServiceRequest, ServiceResponse},
        websocket::Websocket,
    },
    state::PluginHostState,
    websocket::{header_map, open, start},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

const PLUGIN_HEADER: HeaderName = HeaderName::from_static("puffkin-plugin");
const SECRET_HEADER: HeaderName = HeaderName::from_static("puffkin-secret");
const OUR_HEADERS: &str = "puffkin-";

/// Without `TRACE`, whose answer has the secret in it.
const METHODS: [Method; 7] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
];

/// With these a plugin could hide our headers from the service or put a second request behind the
/// first one.
const CONNECTION_HEADERS: [HeaderName; 9] = [
    HOST,
    CONNECTION,
    CONTENT_LENGTH,
    TRANSFER_ENCODING,
    UPGRADE,
    TE,
    TRAILER,
    EXPECT,
    PROXY_AUTHORIZATION,
];

/// A redirect or a proxy would take the secret somewhere else.
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    build_client(|builder| {
        builder
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .no_proxy()
    })
    .unwrap_or_default()
});

/// The hosts and ports of all services, which keeps plugins from connecting to them directly.
#[derive(Clone, Default)]
pub struct ServiceAddresses(Arc<[(String, u16)]>);

impl ServiceAddresses {
    pub fn new<'a>(services: impl IntoIterator<Item = &'a ServiceConfig>) -> Self {
        let addresses = services.into_iter().filter_map(|service| {
            let url = Url::parse(&service.address).ok()?;
            Some((
                without_brackets(url.host_str()?),
                url.port_or_known_default()?,
            ))
        });
        Self(addresses.collect())
    }

    fn on_port(&self, port: u16) -> impl Iterator<Item = &str> {
        let services = self.0.iter().filter(move |(_, other)| *other == port);
        services.map(|(host, _)| host.as_str())
    }

    /// Whether a service is at this address.
    pub async fn contain(&self, address: SocketAddr) -> bool {
        for host in self.on_port(address.port()) {
            // While nobody knows where the service is, it can be everywhere.
            let Ok(mut service) = lookup_host((host, address.port())).await else {
                return true;
            };
            if service.any(|service| is_same_host(service, address)) {
                return true;
            }
        }
        false
    }

    /// Fails if a service is where a connection to this host would go.
    ///
    /// Returns the address that the connection has to use instead of the name, because the name
    /// can lead somewhere else the next time. With TLS this is not needed, since nobody but the
    /// service has a certificate for its name.
    pub async fn check(
        &self,
        host: &str,
        port: u16,
        is_encrypted: bool,
    ) -> io::Result<Option<SocketAddr>> {
        if self.on_port(port).next().is_none() {
            return Ok(None);
        }
        let host = without_brackets(host);
        let name = host.trim_end_matches('.');
        let mut is_service = self.on_port(port).any(|service| service == name);
        let addresses: Vec<_> = lookup_host((host.as_str(), port)).await?.collect();
        for address in &addresses {
            is_service |= self.contain(*address).await;
        }
        if is_service {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "this address belongs to a service, which plugins only reach by its name",
            ));
        }
        match *addresses {
            _ if is_encrypted => Ok(None),
            [address] => Ok(Some(address)),
            // Not every address of a name works, such as IPv6 on a machine without it.
            _ => timeout(CONNECT_TIMEOUT, TcpStream::connect(&*addresses))
                .await??
                .peer_addr()
                .map(Some),
        }
    }

    /// Fails if this request would go to a service.
    pub async fn check_request<B>(
        &self,
        request: &mut hyper::Request<B>,
    ) -> wasmtime_wasi_http::Result<()> {
        let uri = request.uri();
        let host = uri.host().ok_or(HttpError::HttpRequestUriInvalid)?;
        let is_encrypted = uri.scheme() == Some(&Scheme::HTTPS);
        let port = if is_encrypted { 443 } else { 80 };
        let port = uri.port_u16().unwrap_or(port);
        let address = match self.check(host, port, is_encrypted).await {
            Ok(address) => address,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Err(HttpError::HttpRequestDenied);
            }
            Err(error) => return Err(HttpError::Connect(error)),
        };
        if let Some(address) = address {
            let mut parts = uri.clone().into_parts();
            parts.authority = Authority::try_from(address.to_string()).ok();
            *request.uri_mut() =
                Uri::from_parts(parts).map_err(|_| HttpError::HttpRequestUriInvalid)?;
        }
        Ok(())
    }
}

/// IPv6 addresses have brackets in URLs and nowhere else.
fn without_brackets(host: &str) -> String {
    host.trim_matches(['[', ']']).to_ascii_lowercase()
}

fn is_same_host(service: SocketAddr, address: SocketAddr) -> bool {
    service.ip().to_canonical() == address.ip().to_canonical()
        // A service that listens on all addresses of this machine is at each of them.
        || (is_this_machine(service) && is_this_machine(address))
}

fn is_this_machine(mut address: SocketAddr) -> bool {
    let ip: IpAddr = address.ip().to_canonical();
    address.set_port(0);
    ip.is_loopback() || ip.is_unspecified() || UdpSocket::bind(address).is_ok()
}

/// Whether the path leads out of where it starts for some servers, which can decode it first or cut
/// off what comes after a `;`.
fn leads_out(path: &str) -> bool {
    let path = path
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .replace("%2f", "/")
        .replace("%5c", "/")
        .replace("%3b", ";");
    path.split(['/', '\\'])
        .any(|part| part.split(';').next() == Some(".."))
}

/// The address and the headers for a request of a plugin to a service.
fn target(
    service: &ServiceConfig,
    plugin: &str,
    path: &str,
    headers: Vec<(String, String)>,
) -> Result<(Url, HeaderMap), String> {
    let mut url = Url::parse(&service.address).map_err(|error| error.to_string())?;
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path, None),
    };
    if !path.is_empty() && !path.starts_with('/') {
        return Err("the path has to start with /".to_owned());
    }
    // The URL would drop line breaks, and there can be `..` around them.
    if path.contains(char::is_control) || leads_out(path) {
        return Err("the path is invalid".to_owned());
    }
    url.set_path(&format!("{}{path}", url.path().trim_end_matches('/')));
    url.set_query(query);

    let mut headers = header_map(headers)?;
    for name in headers.keys() {
        // Some servers don't tell `_` and `-` apart.
        let is_ours = name.as_str().replace('_', "-").starts_with(OUR_HEADERS);
        if is_ours || CONNECTION_HEADERS.contains(name) {
            return Err(format!("plugins cannot set the header {name}"));
        }
    }
    let value = |text: &str| HeaderValue::try_from(text).map_err(|error| error.to_string());
    headers.insert(PLUGIN_HEADER, value(plugin)?);
    if !service.secret.is_empty() {
        let mut secret = value(&service.secret)?;
        secret.set_sensitive(true);
        headers.insert(SECRET_HEADER, secret);
    }
    Ok((url, headers))
}

/// A service that a plugin may use.
struct Granted {
    service: ServiceConfig,
    plugin: String,
    unloading: CancellationToken,
}

impl PluginHostState {
    fn service(&self, name: &str) -> wasmtime::Result<Result<Granted, ServiceError>> {
        let services = &self.require_server()?.advanced_config.plugins.services;
        let Some(service) = services.get(name) else {
            return Ok(Err(ServiceError::UnknownService));
        };
        if !self.permissions.contains(&service.permission) {
            return Ok(Err(ServiceError::NoPermission));
        }
        Ok(Ok(Granted {
            service: service.clone(),
            plugin: self.name.clone().unwrap_or_default(),
            unloading: self.unloading.clone(),
        }))
    }
}

async fn request(granted: &Granted, request: ServiceRequest) -> Result<ServiceResponse, String> {
    let method = Method::from_bytes(request.method.as_bytes());
    let Some(method) = method.ok().filter(|method| METHODS.contains(method)) else {
        return Err(format!("there is no method {:?}", request.method));
    };
    let (url, headers) = target(
        &granted.service,
        &granted.plugin,
        &request.path,
        request.headers,
    )?;
    let response = CLIENT
        .request(method, url)
        .headers(headers)
        .body(request.body)
        .send()
        .await
        .map_err(|error| failure_message(&error.without_url().into()))?;
    let status = response.status().as_u16();
    let headers = response.headers().iter().map(|(name, value)| {
        let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
        (name.to_string(), value)
    });
    let headers = headers.collect();
    let body = read_limited(response, MAX_BODY_BYTES).await;
    Ok(ServiceResponse {
        status,
        headers,
        body: body.ok_or("the answer breaks off or is too long")?,
    })
}

impl HostWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn send(
        accessor: &Accessor<PluginHostState, Self>,
        service: String,
        message: ServiceRequest,
    ) -> wasmtime::Result<Result<ServiceResponse, ServiceError>> {
        let granted = match accessor.with(|mut host| host.get().service(&service))? {
            Ok(granted) => granted,
            Err(error) => return Ok(Err(error)),
        };
        let answer = request(&granted, message);
        let answer = granted.unloading.run_until_cancelled(answer).await;
        let answer = answer.unwrap_or_else(|| Err("the plugin is being unloaded".to_owned()));
        Ok(answer.map_err(ServiceError::Failed))
    }

    async fn connect(
        accessor: &Accessor<PluginHostState, Self>,
        service: String,
        path: String,
        headers: Vec<(String, String)>,
    ) -> wasmtime::Result<Result<Resource<Websocket>, ServiceError>> {
        let granted = match accessor.with(|mut host| host.get().service(&service))? {
            Ok(granted) => granted,
            Err(error) => return Ok(Err(error)),
        };
        let opened = async {
            let (mut url, headers) = target(&granted.service, &granted.plugin, &path, headers)?;
            let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
            url.set_scheme(scheme)
                .map_err(|()| "the address of the service is invalid")?;
            open(url, headers).await
        };
        let started = start(accessor, opened).await?;
        Ok(started.map_err(ServiceError::Failed))
    }
}

impl Host for PluginHostState {
    fn is_available(&mut self, service: String) -> wasmtime::Result<bool> {
        Ok(self.service(&service)?.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_address_of_this_machine_leads_to_a_service_on_it() {
        let service = ServiceConfig {
            address: "http://localhost:8080/network".to_owned(),
            ..ServiceConfig::default()
        };
        let services = ServiceAddresses::new([&service]);
        for (address, is_closed) in [
            ("127.0.0.1:8080", true),
            ("127.1.2.3:8080", true),
            ("0.0.0.0:8080", true),
            ("[::1]:8080", true),
            ("[::]:8080", true),
            ("[::ffff:127.0.0.1]:8080", true),
            ("127.0.0.1:8081", false),
            // Reserved for examples, so no machine has it.
            ("192.0.2.1:8080", false),
        ] {
            let is_service = services.contain(address.parse().unwrap()).await;
            assert_eq!(is_service, is_closed, "{address}");
        }
    }

    #[test]
    fn paths_stay_below_the_address() {
        let service = ServiceConfig {
            address: "https://example.com/network/".to_owned(),
            ..ServiceConfig::default()
        };
        let url = |path| target(&service, "plugin", path, Vec::new()).map(|(url, _)| url.into());
        for (path, expected) in [
            ("", "https://example.com/network"),
            ("/", "https://example.com/network/"),
            (
                "/a..b/c%2Fd?e=/../f",
                "https://example.com/network/a..b/c%2Fd?e=/../f",
            ),
            ("/ä b#c", "https://example.com/network/%C3%A4%20b%23c"),
        ] {
            assert_eq!(url(path), Ok::<String, _>(expected.to_owned()));
        }
        for path in ["servers", "@evil.com", "/a/../../b", "/a\\..\\b", "/..%5Cb"] {
            assert!(url(path).is_err(), "{path}");
        }
    }
}
