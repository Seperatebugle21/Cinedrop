//! Artwork proxy with a disk cache: images load once, then come from disk
//! (also offline).

use std::net::IpAddr;
use std::path::PathBuf;

use bytes::Bytes;
use sha2::Digest;

use crate::error::{CoreError, CoreResult};
use crate::http::HttpClient;

#[derive(Clone)]
pub struct ImageCache {
    http: HttpClient,
    dir: PathBuf,
}

const MAX_BYTES: usize = 12 * 1024 * 1024;

/// Refuse loopback and private addresses so the proxy cannot reach the LAN.
pub fn url_allowed(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    if !matches!(u.scheme(), "https" | "http") {
        return false;
    }
    let Some(host) = u.host_str() else { return false };
    let host = host.trim_matches(['[', ']']);
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".local") || host.ends_with(".internal") {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()),
            IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00),
        };
    }
    true
}

impl ImageCache {
    pub fn new(http: HttpClient, dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self { http, dir }
    }

    fn path(&self, url: &str) -> PathBuf {
        let h = hex::encode(sha2::Sha256::digest(url.as_bytes()));
        self.dir.join(&h[..2]).join(&h[2..])
    }

    /// Returns (content type, bytes).
    pub async fn get(&self, url: &str) -> CoreResult<(String, Bytes)> {
        if !url_allowed(url) {
            return Err(CoreError::BadRequest("image address not allowed".into()));
        }
        let p = self.path(url);
        if let Ok(b) = tokio::fs::read(&p).await {
            let ct = sniff(&b);
            return Ok((ct, Bytes::from(b)));
        }
        if self.http.local_only() {
            return Err(CoreError::Network("offline".into()));
        }
        let resp = self.http.client.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(CoreError::NotFound("image unavailable".into()));
        }
        let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        if !ct.starts_with("image/") {
            return Err(CoreError::BadRequest("not an image".into()));
        }
        let b = resp.bytes().await?;
        if b.len() > MAX_BYTES {
            return Err(CoreError::BadRequest("image too large".into()));
        }
        if let Some(d) = p.parent() {
            let _ = tokio::fs::create_dir_all(d).await;
        }
        let tmp = p.with_extension("tmp");
        if tokio::fs::write(&tmp, &b).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, &p).await;
        }
        Ok((ct, b))
    }

    pub fn size(&self) -> u64 {
        walkdir::WalkDir::new(&self.dir).into_iter().filter_map(Result::ok).filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::create_dir_all(&self.dir);
    }
}

fn sniff(b: &[u8]) -> String {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else if b.len() > 12 && &b[8..12] == b"WEBP" {
        "image/webp"
    } else if b.starts_with(b"<svg") || b.starts_with(b"<?xml") {
        "image/svg+xml"
    } else {
        "image/jpeg"
    }
    .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn blocks_private_hosts() {
        use super::url_allowed;
        assert!(url_allowed("https://images.metahub.space/poster/small/tt1/img"));
        assert!(!url_allowed("http://127.0.0.1:8080/x.png"));
        assert!(!url_allowed("http://192.168.1.2/x.png"));
        assert!(!url_allowed("http://localhost/x.png"));
        assert!(!url_allowed("file:///etc/passwd"));
    }
}
