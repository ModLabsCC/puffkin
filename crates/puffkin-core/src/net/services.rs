//! Services that run next to the server, such as the API of a hosting platform. Plugins get to them
//! through Puffkin, and some want to hear from the server itself what happens there.

use std::{collections::HashMap, hash::BuildHasher, sync::LazyLock, time::Duration};

use puffkin_config::ServiceConfig;
use reqwest::{
    Client,
    header::{HeaderName, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::entity::player::bedrock_skin::read_limited;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// Proves to a service that a request comes from this server.
pub const SECRET_HEADER: HeaderName = HeaderName::from_static("puffkin-secret");

/// A redirect or a proxy would take the secret somewhere else.
pub static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    puffkin_auth::build_client(|builder| {
        builder
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .no_proxy()
    })
    .unwrap_or_default()
});

/// Who typed a command.
#[derive(Serialize)]
pub struct By {
    pub id: Uuid,
    pub name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    message: String,
}

/// The secret of a service, for [`SECRET_HEADER`].
#[must_use]
pub fn secret_of(service: &ServiceConfig) -> Option<HeaderValue> {
    if service.secret.is_empty() {
        return None;
    }
    let mut secret = HeaderValue::try_from(&service.secret).ok()?;
    secret.set_sensitive(true);
    Some(secret)
}

/// Tells all services that want to know it that everything was saved with `/save-all`. Nobody is the
/// console. Each of them has something to say about it, or why it could not do its part.
pub async fn tell_saved(
    services: &HashMap<String, ServiceConfig, impl BuildHasher>,
    by: Option<By>,
) -> Vec<Result<String, String>> {
    let body = serde_json::json!({ "by": by }).to_string();
    let mut said = Vec::new();
    for (name, service) in services {
        if service.after_save_all.is_empty() {
            continue;
        }
        let answer = ask(service, body.clone()).await;
        said.push(answer.map_err(|problem| format!("{name}: {problem}")));
    }
    said
}

async fn ask(service: &ServiceConfig, body: String) -> Result<String, String> {
    let address = service.address.trim_end_matches('/');
    let mut request = CLIENT
        .post(format!("{address}{}", service.after_save_all))
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body);
    if let Some(secret) = secret_of(service) {
        request = request.header(SECRET_HEADER, secret);
    }
    let response = (request.send().await).map_err(|error| error.without_url().to_string())?;
    let status = response.status();
    let body = read_limited(response, MAX_ANSWER_BYTES).await;
    let answer: Answer = body
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default();
    if status.is_success() {
        Ok(answer.message)
    } else if answer.message.is_empty() {
        Err(format!("the answer was {status}"))
    } else {
        Err(answer.message)
    }
}

#[cfg(test)]
mod tests {
    use std::{net::Ipv4Addr, sync::Arc};

    use axum::{
        Router,
        extract::{Path, State},
        http::{HeaderMap, StatusCode},
        routing::post,
    };
    use tokio::sync::Mutex;

    use super::*;

    type Heard = Arc<Mutex<Vec<String>>>;

    async fn answer(
        State(heard): State<Heard>,
        Path(path): Path<String>,
        headers: HeaderMap,
        body: String,
    ) -> (StatusCode, &'static str) {
        let secret = headers
            .get(SECRET_HEADER)
            .and_then(|value| value.to_str().ok());
        let secret = secret.unwrap_or("no secret");
        heard.lock().await.push(format!("{path} {secret} {body}"));
        match path.as_str() {
            "cloud/saved" => (StatusCode::OK, r#"{"message":"Saved as version 2"}"#),
            "cloud/busy" => (StatusCode::CONFLICT, r#"{"message":"Not now"}"#),
            "cloud/quiet" => (StatusCode::NO_CONTENT, ""),
            _ => (StatusCode::NOT_FOUND, "nothing"),
        }
    }

    #[tokio::test]
    async fn services_hear_who_saved() -> Result<(), Box<dyn std::error::Error>> {
        let heard = Heard::default();
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = format!("http://{}/cloud/", listener.local_addr()?);
        let router = Router::new()
            .route("/{*path}", post(answer))
            .with_state(heard.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let tell = async |path: &str, secret: &str, by: Option<By>| {
            let service = ServiceConfig {
                address: address.clone(),
                secret: secret.to_owned(),
                after_save_all: path.to_owned(),
                ..ServiceConfig::default()
            };
            let said = tell_saved(&HashMap::from([("cloud".to_owned(), service)]), by).await;
            (said, heard.lock().await.pop())
        };

        let pia = By {
            id: Uuid::nil(),
            name: "Pia".to_owned(),
        };
        let (said, asked) = tell("/saved", "s3cret", Some(pia)).await;
        assert_eq!(said, [Ok("Saved as version 2".to_owned())]);
        let by = r#"{"by":{"id":"00000000-0000-0000-0000-000000000000","name":"Pia"}}"#;
        assert_eq!(asked, Some(format!("cloud/saved s3cret {by}")));

        let (said, asked) = tell("/busy", "", None).await;
        assert_eq!(said, [Err("cloud: Not now".to_owned())]);
        assert_eq!(
            asked.as_deref(),
            Some(r#"cloud/busy no secret {"by":null}"#)
        );
        assert_eq!(tell("/quiet", "", None).await.0, [Ok(String::new())]);
        let (said, _) = tell("/other", "", None).await;
        assert_eq!(
            said,
            [Err("cloud: the answer was 404 Not Found".to_owned())]
        );

        // Most services do not want to know it.
        assert_eq!(tell("", "s3cret", None).await, (Vec::new(), None));
        Ok(())
    }
}
