//! Services that whoever runs the server offers to plugins, such as an API of a hosting platform
//!
//! A service is in `[plugins.services]` of `puffkin.toml`. It has a permission of its own, which
//! the plugin asks for in its metadata like any other. The server knows the address and tells the
//! service which plugin asks, so no plugin can pretend to be another one
//!
//! # A crate for a service
//!
//! Plugins should not have to know the paths of a service. Put them into a crate, and let it work
//! on servers that don't have the service:
//!
//! ```rust,ignore
//! //! The network of My Cloud
//!
//! use puffkin_plugin_api::services::{Service, ServiceError, ServiceRequest};
//!
//! /// Add this to the permissions of your plugin
//! pub const NETWORK: &str = "my_cloud.network";
//!
//! const CLOUD: Service = Service::new("my_cloud");
//!
//! #[derive(serde::Deserialize)]
//! pub struct Server {
//!     pub name: String,
//!     pub players: u32,
//! }
//!
//! /// Whether the plugin runs in My Cloud and may see the network
//! pub fn is_available() -> bool {
//!     CLOUD.is_available()
//! }
//!
//! pub async fn servers() -> Result<Vec<Server>, ServiceError> {
//!     let answer = CLOUD.get("/servers").await?;
//!     serde_json::from_slice(&answer.body).map_err(|error| ServiceError::Failed(error.to_string()))
//! }
//!
//! pub async fn start(server: &str) -> Result<(), ServiceError> {
//!     let request = ServiceRequest::new("POST", format!("/servers/{server}/start"));
//!     let answer = CLOUD.send(request).await?;
//!     match answer.status {
//!         200..300 => Ok(()),
//!         status => Err(ServiceError::Failed(format!("My Cloud answered with {status}"))),
//!     }
//! }
//! ```
//!
//! A plugin that uses it:
//!
//! ```rust,ignore
//! fn metadata(&self) -> PluginMetadata {
//!     PluginMetadata {
//!         permissions: vec![my_cloud::NETWORK.into()],
//!         // ...
//!     }
//! }
//!
//! async fn on_load(&self, context: Context) -> Result<()> {
//!     if my_cloud::is_available() {
//!         let servers = my_cloud::servers().await?;
//!         tracing::info!("There are {} servers", servers.len());
//!     }
//!     Ok(())
//! }
//! ```
//!
//! Ask a service in a task of its own when a player waits for something else, as
//! [`scheduler::spawn`](crate::scheduler::spawn) starts it. The server stands still for a while
//! when a callback waits

use crate::WebSocket;
pub use crate::host::services::{ServiceError, ServiceRequest, ServiceResponse};
use crate::host::services::{connect, is_available, send};

/// A service by its name in the settings of the server
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Service {
    name: &'static str,
}

impl Service {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self { name }
    }

    /// Whether this server offers the service and the plugin has its permission
    #[must_use]
    pub fn is_available(self) -> bool {
        is_available(self.name)
    }

    /// Sends a request and waits for the whole answer
    ///
    /// It is an answer too when the service refuses, so look at its status. Fails after 30 seconds
    /// and with more than 16 MiB
    ///
    /// # Errors
    ///
    /// Fails without the service or its permission, and if no answer comes
    pub async fn send(self, request: ServiceRequest) -> Result<ServiceResponse, ServiceError> {
        send(self.name.into(), request).await
    }

    /// Loads what is at this path, such as `/servers?online=true`
    ///
    /// # Errors
    ///
    /// Like [`send`](Self::send)
    pub async fn get(self, path: impl Into<String>) -> Result<ServiceResponse, ServiceError> {
        self.send(ServiceRequest::new("GET", path)).await
    }

    /// Connects with a WebSocket, for services that say something by themselves
    ///
    /// # Errors
    ///
    /// Fails without the service or its permission, and if there is no connection after 10 seconds
    pub async fn connect(self, path: impl Into<String>) -> Result<WebSocket, ServiceError> {
        connect(self.name.into(), path.into(), Vec::new()).await
    }
}

impl ServiceRequest {
    /// A request without a body. The path comes behind the address of the service
    #[must_use]
    pub fn new(method: &str, path: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            path: path.into(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    #[must_use]
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    #[must_use]
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }
}

impl From<ServiceError> for String {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::UnknownService => "this server does not offer the service".into(),
            ServiceError::NoPermission => "the plugin needs the permission of the service".into(),
            ServiceError::Failed(reason) => reason,
        }
    }
}
