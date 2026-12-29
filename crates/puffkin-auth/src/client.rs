//! HTTP client utilities.

use reqwest::{Certificate, Client, ClientBuilder};

/// Builds an HTTP client that trusts the root certificates of the system.
///
/// Many small containers have none, and then no client can be built. Those get Mozilla's from
/// `webpki-root-certs`, and so does Android, where the default `rustls-platform-verifier` assumes an
/// app runtime (JVM/JNI) and panics in a standalone binary (e.g. in Termux).
pub fn build_client(configure: impl Fn(ClientBuilder) -> ClientBuilder) -> reqwest::Result<Client> {
    // reqwest uses `rustls-no-provider`, so install AWS-LC before creating clients.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    if !cfg!(target_os = "android")
        && let Ok(client) = configure(Client::builder()).build()
    {
        return Ok(client);
    }
    let certs = webpki_root_certs::TLS_SERVER_ROOT_CERTS
        .iter()
        .filter_map(|c| Certificate::from_der(c.as_ref()).ok());
    configure(Client::builder()).tls_certs_only(certs).build()
}
