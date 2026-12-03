//! Shared HTTP client with a SQLite-backed response cache. When the network
//! fails, a stale cached response is served instead of an error so the app keeps
//! working offline.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::db::{now, Db};
use crate::error::{CoreError, CoreResult};

#[derive(Clone)]
pub struct HttpClient {
    pub client: reqwest::Client,
    /// Client without a total timeout, for long downloads and streams.
    pub streaming: reqwest::Client,
    db: Db,
    local_only: Arc<AtomicBool>,
}

const USER_AGENT: &str = concat!("Cinedrop/", env!("CARGO_PKG_VERSION"));

fn builder() -> reqwest::ClientBuilder {
    let mut b = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(60));
    // Extra trusted roots (corporate proxies etc.).
    for var in ["CINEDROP_EXTRA_CA_FILE", "SSL_CERT_FILE"] {
        if let Ok(path) = std::env::var(var) {
            if let Ok(pem) = std::fs::read(&path) {
                if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem) {
                    for c in certs {
                        b = b.add_root_certificate(c);
                    }
                }
            }
        }
    }
    b
}

impl HttpClient {
    pub fn new(db: Db) -> anyhow::Result<Self> {
        Ok(Self {
            client: builder().timeout(Duration::from_secs(20)).build()?,
            streaming: builder().read_timeout(Duration::from_secs(30)).build()?,
            db,
            local_only: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn set_local_only(&self, v: bool) {
        self.local_only.store(v, Ordering::Relaxed);
    }
    pub fn local_only(&self) -> bool {
        self.local_only.load(Ordering::Relaxed)
    }

    fn cached(&self, key: &str, allow_stale: bool) -> Option<String> {
        self.db
            .with(|c| {
                c.query_row("SELECT body, expires_at FROM http_cache WHERE key=?1", [key], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                })
            })
            .ok()
            .and_then(|(body, exp)| (allow_stale || exp > now()).then_some(body))
    }

    fn store(&self, key: &str, body: &str, ttl: Duration) {
        let t = now();
        let _ = self.db.with(|c| {
            c.execute(
                "INSERT INTO http_cache(key, body, fetched_at, expires_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(key) DO UPDATE SET body=excluded.body, fetched_at=excluded.fetched_at, expires_at=excluded.expires_at",
                rusqlite::params![key, body, t, t + ttl.as_secs() as i64],
            )
        });
    }

    /// GET a JSON document, cached for `ttl`. `headers` are sent but not part of
    /// the cache key unless included in `cache_key`.
    pub async fn get_json_cached<T: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        ttl: Duration,
    ) -> CoreResult<T> {
        let text = self.get_text_cached(url, headers, ttl).await?;
        serde_json::from_str(&text).map_err(|e| CoreError::Upstream(format!("unexpected response from {}: {e}", host(url))))
    }

    pub async fn get_text_cached(&self, url: &str, headers: &[(&str, &str)], ttl: Duration) -> CoreResult<String> {
        if let Some(body) = self.cached(url, false) {
            return Ok(body);
        }
        if self.local_only() {
            return self
                .cached(url, true)
                .ok_or_else(|| CoreError::Network("local-only mode is on".into()));
        }
        match self.fetch_text(url, headers).await {
            Ok(body) => {
                self.store(url, &body, ttl);
                Ok(body)
            }
            Err(e @ CoreError::NotFound(_)) => Err(e),
            Err(e) => {
                if let Some(stale) = self.cached(url, true) {
                    tracing::warn!("serving stale cache for {}: {e}", host(url));
                    Ok(stale)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Uncached GET returning JSON.
    pub async fn get_json<T: DeserializeOwned>(&self, url: &str, headers: &[(&str, &str)]) -> CoreResult<T> {
        if self.local_only() {
            return Err(CoreError::Network("local-only mode is on".into()));
        }
        let text = self.fetch_text(url, headers).await?;
        serde_json::from_str(&text).map_err(|e| CoreError::Upstream(format!("unexpected response from {}: {e}", host(url))))
    }

    async fn fetch_text(&self, url: &str, headers: &[(&str, &str)]) -> CoreResult<String> {
        let mut req = self.client.get(url);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut attempt = 0;
        loop {
            attempt += 1;
            let res = req.try_clone().expect("GET is clonable").send().await;
            match res {
                Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                    return Err(CoreError::NotFound(format!("{} has no such item", host(url))))
                }
                Ok(r) if r.status().is_server_error() || r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    if attempt >= 3 {
                        return Err(CoreError::Upstream(format!("{} answered {}", host(url), r.status())));
                    }
                }
                Ok(r) if !r.status().is_success() => {
                    return Err(CoreError::Upstream(format!("{} answered {}", host(url), r.status())))
                }
                Ok(r) => return Ok(r.text().await?),
                Err(e) if attempt >= 2 || !(e.is_timeout() || e.is_connect()) => return Err(e.into()),
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_millis(300 * attempt)).await;
        }
    }

    pub fn clear_cache(&self) -> CoreResult<()> {
        self.db.with(|c| c.execute("DELETE FROM http_cache", []))?;
        Ok(())
    }

    pub fn prune_cache(&self) {
        // Keep stale entries for a week as an offline fallback.
        let _ = self.db.with(|c| c.execute("DELETE FROM http_cache WHERE expires_at < ?1", [now() - 7 * 86400]));
    }
}

pub fn host(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "the service".into())
}
