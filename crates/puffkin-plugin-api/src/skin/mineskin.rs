//! Skins from <https://mineskin.org>

use serde::Deserialize;

use super::KeptSkin;
use crate::Result;

#[derive(Deserialize)]
struct Answer {
    skin: Option<Found>,
}

#[derive(Deserialize)]
struct Found {
    texture: Texture,
}

#[derive(Deserialize)]
struct Texture {
    data: TextureData,
}

#[derive(Deserialize)]
struct TextureData {
    value: String,
    signature: Option<String>,
}

/// The id at the end of an address or the id itself
pub(super) fn id(address: &str) -> Result<&str> {
    let id = address.trim_end_matches('/').rsplit('/').next();
    let is_id = |id: &&str| {
        !id.is_empty()
            && (id.bytes()).all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    id.filter(is_id)
        .ok_or_else(|| format!("`{address}` is not a skin on MineSkin"))
}

pub(super) async fn load(id: &str) -> Result<KeptSkin> {
    let (status, answer) = web::get("api.mineskin.org", &format!("/v2/skins/{id}"))
        .await
        .map_err(|error| format!("Cannot reach MineSkin: {error}"))?;
    match status {
        200..=299 => read(&answer),
        404 => Err(format!("MineSkin has no skin {id}")),
        _ => Err(format!("MineSkin answered {status}")),
    }
}

fn read(answer: &[u8]) -> Result<KeptSkin> {
    let answer: Answer = serde_json::from_slice(answer)
        .map_err(|error| format!("Cannot read the answer of MineSkin: {error}"))?;
    let data = answer.skin.ok_or("MineSkin has no such skin")?.texture.data;
    Ok(KeptSkin::new(data.value, data.signature))
}

#[cfg(target_family = "wasm")]
mod web {
    use std::time::Duration;

    use wasip3::{
        http::{
            client,
            types::{ErrorCode, Fields, Request, RequestOptions, Response, Scheme},
        },
        wit_bindgen::StreamResult,
        wit_future,
    };

    use crate::Result;

    const TIMEOUT: Duration = Duration::from_secs(10);
    const MAX_SIZE: usize = 256 * 1024;

    /// The status and the body of a page
    pub async fn get(host: &str, path: &str) -> Result<(u16, Vec<u8>)> {
        let headers = Fields::from_list(&[
            ("accept".into(), b"application/json".to_vec()),
            ("user-agent".into(), b"puffkin-plugin".to_vec()),
        ]);
        let headers = headers.map_err(|error| error.to_string())?;
        let options = RequestOptions::new();
        let timeout = TIMEOUT.as_nanos() as u64;
        let _ = options.set_connect_timeout(Some(timeout));
        let _ = options.set_first_byte_timeout(Some(timeout));
        let _ = options.set_between_bytes_timeout(Some(timeout));
        let (_, trailers) = wit_future::new(|| Ok(None));
        let (request, _sent) = Request::new(headers, None, trailers, Some(options));
        (request.set_scheme(Some(&Scheme::Https)))
            .and_then(|()| request.set_authority(Some(host)))
            .and_then(|()| request.set_path_with_query(Some(path)))
            .map_err(|()| "this is not an address".to_owned())?;
        let response = client::send(request).await.map_err(describe)?;
        let status = response.get_status_code();
        let (_, done) = wit_future::new(|| Ok(()));
        let (mut body, trailers) = Response::consume_body(response, done);
        let mut answer = Vec::new();
        loop {
            let (result, part) = body.read(Vec::with_capacity(16 * 1024)).await;
            answer.extend(part);
            if answer.len() > MAX_SIZE {
                return Err("the answer is too long".into());
            }
            if !matches!(result, StreamResult::Complete(_)) {
                break;
            }
        }
        drop(body);
        trailers.await.map_err(describe)?;
        Ok((status, answer))
    }

    fn describe(error: ErrorCode) -> String {
        match error {
            ErrorCode::HttpRequestDenied => "the plugin needs the permission http.outbound".into(),
            error => error.to_string(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod web {
    use crate::Result;

    #[expect(clippy::unused_async, reason = "the one of Wasm plugins waits")]
    pub async fn get(_host: &str, _path: &str) -> Result<(u16, Vec<u8>)> {
        Err("only Wasm plugins can do that".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_ends_with_the_id() {
        let id_of = "0123456789abcdef";
        for address in [
            "0123456789abcdef",
            "https://minesk.in/0123456789abcdef",
            "https://mineskin.org/skins/0123456789abcdef/",
        ] {
            assert_eq!(id(address), Ok(id_of));
        }
        assert!(id("https://minesk.in/a?b").is_err());
        assert!(id("").is_err());
    }

    #[test]
    fn reads_the_answer_of_mineskin() {
        let answer = br#"{"success":true,"skin":{"uuid":"0123","name":null,"variant":"slim",
            "texture":{"data":{"value":"dGV4dHVyZQ==","signature":"c2lnbg=="},
            "hash":{"skin":"ab"},"url":{"skin":"http://textures.minecraft.net/texture/ab"}}}}"#;
        let skin = read(answer).ok().map(|kept| (kept.value, kept.signature));
        assert_eq!(skin, Some(("dGV4dHVyZQ==".into(), Some("c2lnbg==".into()))));
        assert!(read(br#"{"success":false,"errors":[]}"#).is_err());
    }
}
