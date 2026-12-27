//! The real HTTP client: secure (https) addresses only, with a descriptive
//! User-Agent, timeouts, size limits, and a polite gap between requests to
//! each site.
//!
//! Everything the app sends or fetches goes through here, which is what lets
//! "Stay offline" promise that nothing does.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use ureq::{RequestBuilder, http::HeaderValue, typestate::WithoutBody};

use super::sources::{FetchError, Http};

const USER_AGENT: &str = concat!(
    "Solander/",
    env!("CARGO_PKG_VERSION"),
    " (personal desktop app for tracking books, films, TV and games)"
);
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 15 * 1024 * 1024;
const MAX_REDIRECTS: u32 = 5;

pub struct HttpClient {
    agent: ureq::Agent,
    last_request: Mutex<HashMap<String, Instant>>,
    offline: Arc<AtomicBool>,
}

impl HttpClient {
    /// `offline` is the app's "Stay offline" switch. While it's on, every
    /// request is refused here, before anything is sent.
    pub fn new(offline: Arc<AtomicBool>) -> Self {
        // rustls now nudges towards its aws-lc backend for post-quantum key
        // exchange. That backend needs CMake and NASM to build on Windows, and
        // post-quantum protection adds nothing to downloading public cover art,
        // so ring it is.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .max_redirects(MAX_REDIRECTS)
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent(USER_AGENT)
            .build();
        Self {
            agent: config.into(),
            last_request: Mutex::new(HashMap::new()),
            offline,
        }
    }

    /// Starts a request once it's allowed and it's this site's turn.
    fn request(&self, url: &str) -> Result<RequestBuilder<WithoutBody>, FetchError> {
        self.check(url)?;
        self.wait_turn(url);
        // The switch may have been flipped during the wait.
        self.check(url)?;
        let request = self.agent.get(url);
        Ok(if is_test_server(url) {
            request.config().https_only(false).build()
        } else {
            request
        })
    }

    fn check(&self, url: &str) -> Result<(), FetchError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(FetchError::Offline);
        }
        if !is_secure(url) {
            return Err(FetchError::Insecure);
        }
        Ok(())
    }

    /// Waits so requests to one site stay within its published limits.
    fn wait_turn(&self, url: &str) {
        let host = host_of(url).to_owned();
        let gap = minimum_gap(&host);
        let mut last = self
            .last_request
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = last.get(&host) {
            let wait = gap.saturating_sub(previous.elapsed());
            if !wait.is_zero() {
                thread::sleep(wait);
            }
        }
        last.insert(host, Instant::now());
    }
}

impl Http for HttpClient {
    fn get_json(&self, url: &str, query: &[(&str, String)]) -> Result<Value, FetchError> {
        read_json(with_query(self.request(url)?, query))
    }

    fn get_json_with_secret(
        &self,
        url: &str,
        query: &[(&str, String)],
        header: &str,
        secret: &str,
    ) -> Result<Value, FetchError> {
        let mut secret = HeaderValue::from_str(secret).map_err(|_| FetchError::Refused)?;
        secret.set_sensitive(true);
        // A redirect would take the secret along to wherever it pointed.
        let request = self.request(url)?.config().max_redirects(0).build();
        read_json(with_query(request, query).header(header, secret))
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let mut response = self.request(url)?.call().map_err(convert)?;
        response
            .body_mut()
            .with_config()
            .limit(MAX_IMAGE_BYTES)
            .read_to_vec()
            .map_err(convert)
    }
}

fn with_query(
    mut request: RequestBuilder<WithoutBody>,
    query: &[(&str, String)],
) -> RequestBuilder<WithoutBody> {
    request = request.header("Accept", "application/json");
    for (key, value) in query {
        request = request.query(*key, value);
    }
    request
}

fn read_json(request: RequestBuilder<WithoutBody>) -> Result<Value, FetchError> {
    let mut response = request.call().map_err(convert)?;
    if response.status().is_redirection() {
        return Err(FetchError::BadData("it pointed somewhere else".to_owned()));
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_JSON_BYTES)
        .read_json()
        .map_err(|error| FetchError::BadData(error.to_string()))
}

fn convert(error: ureq::Error) -> FetchError {
    match error {
        ureq::Error::StatusCode(404 | 410) => FetchError::NotFound,
        ureq::Error::StatusCode(429) => FetchError::RateLimited,
        ureq::Error::StatusCode(401 | 403) => FetchError::Refused,
        ureq::Error::RequireHttpsOnly(_) => FetchError::Insecure,
        other => FetchError::Network(other.to_string()),
    }
}

/// Whether an address may be fetched. Only https: with plain http, anyone on
/// the network in between can see what's asked for and swap what comes back.
pub fn is_secure(url: &str) -> bool {
    url.starts_with("https://") || is_test_server(url)
}

/// Tests and debug builds can also use a server running on this computer.
fn is_test_server(url: &str) -> bool {
    cfg!(any(test, debug_assertions))
        && url.strip_prefix("http://127.0.0.1:").is_some_and(|rest| {
            let port = rest.split('/').next().unwrap_or_default();
            !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// The site an address is on, with its port if it has one.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest)
}

/// Apple allows about 20 searches a minute and TVmaze 20 calls per 10 seconds;
/// the others publish no number, so stay gentle.
fn minimum_gap(host: &str) -> Duration {
    let millis = match host {
        "itunes.apple.com" => 3_200,
        "api.tvmaze.com" => 600,
        host if host.ends_with("steampowered.com") => 1_200,
        host if host.ends_with("openlibrary.org") => 500,
        _ => 150,
    };
    Duration::from_millis(millis)
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::mpsc::{self, Receiver},
    };

    use super::*;

    fn client() -> HttpClient {
        HttpClient::new(Arc::default())
    }

    /// Answers every request with `reply`, and passes on what it was asked.
    fn serve(reply: String) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (send, asked) = mpsc::channel();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0u8; 8192];
                let length = stream.read(&mut request).unwrap_or(0);
                let _ = send.send(String::from_utf8_lossy(&request[..length]).into_owned());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (address, asked)
    }

    fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn redirect(to: &str) -> String {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    }

    const SOON: Duration = Duration::from_millis(300);

    #[test]
    fn hosts_are_read_from_urls() {
        assert_eq!(
            host_of("https://api.tvmaze.com/search/shows?q=x"),
            "api.tvmaze.com"
        );
        assert_eq!(
            host_of("http://127.0.0.1:8765/search.json"),
            "127.0.0.1:8765"
        );
        assert_eq!(host_of("https://a.example\\@b.example/"), "a.example");
        assert_eq!(
            minimum_gap("itunes.apple.com"),
            Duration::from_millis(3_200)
        );
        assert_eq!(
            minimum_gap("covers.openlibrary.org"),
            Duration::from_millis(500)
        );
    }

    #[test]
    fn only_secure_addresses_are_fetched() {
        assert!(is_secure("https://static.tvmaze.com/a.jpg"));
        for url in [
            "http://static.tvmaze.com/a.jpg",
            "http://127.0.0.1:80@evil.example/a.jpg",
            "http://127.0.0.1.evil.example:80/a.jpg",
            "http://192.168.1.1:80/a.jpg",
            "ftp://static.tvmaze.com/a.jpg",
            "file:///C:/a.jpg",
            "//static.tvmaze.com/a.jpg",
            "",
        ] {
            assert!(!is_secure(url), "{url}");
            assert_eq!(client().get_bytes(url), Err(FetchError::Insecure), "{url}");
        }
    }

    #[test]
    fn staying_offline_means_nothing_is_sent() {
        let (address, asked) = serve(ok("{}"));
        let offline = Arc::new(AtomicBool::new(true));
        let http = HttpClient::new(offline.clone());
        assert_eq!(http.get_json(&address, &[]), Err(FetchError::Offline));
        assert_eq!(http.get_bytes(&address), Err(FetchError::Offline));
        assert_eq!(
            http.get_json_with_secret(&address, &[], "x-key", "s"),
            Err(FetchError::Offline)
        );
        assert!(asked.recv_timeout(SOON).is_err(), "something was sent");

        offline.store(false, Ordering::SeqCst);
        assert!(http.get_json(&address, &[]).is_ok());
        assert!(asked.recv_timeout(SOON).is_ok());
    }

    #[test]
    fn secrets_stay_out_of_the_address_and_off_other_sites() {
        let (address, asked) = serve(ok("{\"fine\":true}"));
        let query = [("steamid", "7656".to_owned())];
        let answer = client()
            .get_json_with_secret(&format!("{address}/games"), &query, "x-key", "SECRET")
            .unwrap();
        assert_eq!(answer["fine"], true);
        let request = asked.recv_timeout(SOON).unwrap();
        assert!(
            request.starts_with("GET /games?steamid=7656 HTTP/1.1"),
            "{request}"
        );
        assert!(request.contains("x-key: SECRET"), "{request}");

        // A redirect to another site isn't followed, so it never sees the key.
        let (elsewhere, asked_elsewhere) = serve(ok("{}"));
        let (address, _asked) = serve(redirect(&elsewhere));
        let answer = client().get_json_with_secret(&address, &[], "x-key", "SECRET");
        assert!(matches!(answer, Err(FetchError::BadData(_))), "{answer:?}");
        assert!(asked_elsewhere.recv_timeout(SOON).is_err());

        // A key with a line break in it can't add headers of its own.
        let answer = client().get_json_with_secret(&address, &[], "x-key", "a\r\nHost: b");
        assert_eq!(answer, Err(FetchError::Refused));
    }

    #[test]
    fn huge_answers_are_cut_off() {
        let claimed = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            u64::MAX / 2,
            "x".repeat(64)
        );
        let (address, _asked) = serve(claimed);
        assert!(client().get_bytes(&address).is_err());
        assert!(client().get_json(&address, &[]).is_err());
    }
}
