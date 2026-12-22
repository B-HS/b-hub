use std::time::Duration;

use axum::body::Bytes;
use futures_util::TryStreamExt;
use reqwest::{
    Response, StatusCode,
    header::{LOCATION, USER_AGENT},
};
use url::Url;

use super::{BadgeDescription, Badges};
use crate::{assets, public_host};

const TIMEOUT: Duration = Duration::from_secs(8);
const MAX_REDIRECTS: usize = 3;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const CLIENT: &str = "Mozilla/5.0 Badge-Generator/1.0";

/// Finds an icon that comes with this server.
fn local_icon(name: &str) -> Option<Bytes> {
    ["svg", "png"]
        .into_iter()
        .find_map(|extension| assets::find(&format!("icon/{name}.{extension}")))
        .map(Bytes::from_static)
}

/// Whether a file is a picture of a kind that can be drawn.
fn is_picture(file: &[u8]) -> bool {
    let is_bitmap = file.starts_with(b"\x89PNG")
        || file.starts_with(b"\xff\xd8\xff")
        || file.starts_with(b"GIF")
        || (file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP"));
    is_bitmap || std::str::from_utf8(file).is_ok_and(|text| text.contains("<svg"))
}

fn is_allowed(address: &Url) -> bool {
    address.scheme() == "https" && address.host_str().is_some_and(public_host::is_public)
}

async fn read(response: Response) -> Option<Bytes> {
    if response.content_length().is_some_and(|length| length > MAX_BYTES as u64) {
        return None;
    }
    let mut file = Vec::new();
    let mut chunks = std::pin::pin!(response.bytes_stream());
    while let Some(chunk) = chunks.try_next().await.ok()? {
        file.extend_from_slice(&chunk);
        if file.len() > MAX_BYTES {
            return None;
        }
    }
    Some(file.into())
}

impl Badges {
    pub(super) async fn icon(&self, badge: &BadgeDescription) -> Option<Bytes> {
        if badge.icon_url.is_empty() {
            return local_icon(&badge.icon);
        }
        let address = &badge.icon_url;
        if let Some(icon) = self.icons.get(address).await {
            return Some(icon);
        }
        if self.failed_icons.contains_key(address) {
            return None;
        }
        let icon = tokio::time::timeout(TIMEOUT, self.download_icon(address)).await.ok().flatten();
        match &icon {
            Some(icon) => self.icons.insert(address.clone(), icon.clone()).await,
            None => self.failed_icons.insert(address.clone(), ()).await,
        }
        icon
    }

    /// Downloads an icon, checking every address on the way.
    async fn download_icon(&self, address: &str) -> Option<Bytes> {
        let mut address = Url::parse(address).ok()?;
        for _ in 0..=MAX_REDIRECTS {
            if !is_allowed(&address) {
                return None;
            }
            let response = self.outbound.get_guarded(&address).header(USER_AGENT, CLIENT).send().await.ok()?;
            if response.status().is_redirection() {
                address = address.join(response.headers().get(LOCATION)?.to_str().ok()?).ok()?;
                continue;
            }
            if response.status() != StatusCode::OK {
                return None;
            }
            return read(response).await.filter(|file| is_picture(file));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_local_icons_by_name() {
        assert!(local_icon("docker").is_some());
        assert!(local_icon("bicon").is_some());
        for name in ["", "unknown", "../favicon", "docker.svg"] {
            assert!(local_icon(name).is_none(), "{name}");
        }
    }

    #[test]
    fn recognizes_pictures() {
        assert!(is_picture(b"\x89PNG\r\n\x1a\n"));
        assert!(is_picture(b"<?xml version=\"1.0\"?><svg/>"));
        for file in [&b""[..], b"<html>", b"\0\0\x01\0"] {
            assert!(!is_picture(file));
        }
    }

    #[test]
    fn asks_only_public_hosts() {
        let is_allowed = |address: &str| is_allowed(&address.parse().unwrap());
        assert!(is_allowed("https://example.test/icon.svg"));
        for address in [
            "http://example.test/icon.svg",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost/",
            "file:///etc/passwd",
        ] {
            assert!(!is_allowed(address), "{address}");
        }
    }
}
