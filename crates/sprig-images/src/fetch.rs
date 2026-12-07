//! Get the bytes of an image: from a server ([`Fetcher`]) or from the disk
//! ([`read_local`]), with limits (#59).
//!
//! [`Fetcher::fetch`] blocks: call it on a background thread.

use std::{
    fs::File,
    io::Read as _,
    net::{IpAddr, SocketAddr},
    path::Path,
    time::{Duration, Instant},
};

use ureq::{
    Agent,
    config::Config,
    http::{StatusCode, header::LOCATION},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};
use url::Url;

/// Most bytes of one image file: 20 MB (#59 Q2).
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// Most time for one remote image, with all redirects and the body: 10 s
/// (#59 Q2). A slow server cannot keep a request open longer.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// Most redirects for one remote image (#59).
pub const MAX_REDIRECTS: u32 = 5;

/// The image types that the request asks for (the formats of
/// [`crate::Format`]). The server can send other bytes: [`crate::decode`]
/// checks them.
const ACCEPT: &str = "image/png,image/jpeg,image/gif,image/webp";

/// The URL schemes of remote images.
const SCHEMES: [&str; 2] = ["http", "https"];

/// The settings of a [`Fetcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchConfig {
    /// Most bytes of one image.
    pub max_bytes: u64,
    /// Most time for one image, redirects and body included.
    pub timeout: Duration,
    /// Most redirects.
    pub max_redirects: u32,
    /// The `User-Agent` header: the app name and version only.
    pub user_agent: String,
}

impl FetchConfig {
    /// The limits of #59, with `user_agent`.
    pub fn new(user_agent: impl Into<String>) -> Self {
        Self {
            max_bytes: MAX_BYTES,
            timeout: TIMEOUT,
            max_redirects: MAX_REDIRECTS,
            user_agent: user_agent.into(),
        }
    }
}

/// Why a remote or local image could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FetchError {
    /// The URL is not a valid `http` or `https` URL.
    #[error("not an http or https URL")]
    BadUrl,
    /// The host has only link-local addresses (for example the cloud
    /// metadata address `169.254.169.254`).
    #[error("the address is link-local")]
    LinkLocal,
    /// The server answered with an error status.
    #[error("the server answered {0}")]
    Status(u16),
    /// The image is larger than the byte limit.
    #[error("the image is larger than {0} bytes")]
    TooLarge(u64),
    /// The request took longer than the time limit.
    #[error("the request took too long")]
    Timeout,
    /// More redirects than the limit.
    #[error("too many redirects")]
    TooManyRedirects,
    /// A redirect to `http` from `https`, to another scheme, or with no
    /// valid `Location`.
    #[error("a redirect that is not allowed")]
    BadRedirect,
    /// Any other network or file error.
    #[error("{0}")]
    Other(String),
}

/// An HTTP client for remote images. One for the app: it keeps
/// connections open for the next image from the same server.
#[derive(Debug, Clone)]
pub struct Fetcher {
    agent: Agent,
    config: FetchConfig,
}

impl Fetcher {
    /// A client with `config`.
    pub fn new(config: FetchConfig) -> Self {
        let agent_config = Config::builder()
            // Redirects are followed in `fetch`, so each one is checked.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            // No proxy from the environment: the address check below must
            // see the real server address.
            .proxy(None)
            .user_agent(config.user_agent.as_str())
            .accept(ACCEPT)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .build();
        let agent = Agent::with_parts(
            agent_config,
            DefaultConnector::default(),
            NoLinkLocal::default(),
        );
        Self { agent, config }
    }

    /// The settings of this client.
    pub fn config(&self) -> &FetchConfig {
        &self.config
    }

    /// GET the image at `url`. Blocks until the body is read, an error, or
    /// the time limit.
    pub fn fetch(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let deadline = Instant::now() + self.config.timeout;
        let mut url = clean_url(Url::parse(url).map_err(|_| FetchError::BadUrl)?)
            .ok_or(FetchError::BadUrl)?;
        let mut redirects = 0;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())
                .ok_or(FetchError::Timeout)?;
            let response = self
                .agent
                .get(url.as_str())
                .config()
                .timeout_global(Some(left))
                .build()
                .call()
                .map_err(from_ureq)?;
            let status = response.status();
            if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
                if redirects == self.config.max_redirects {
                    return Err(FetchError::TooManyRedirects);
                }
                redirects += 1;
                url = redirect_target(&url, response.headers().get(LOCATION))?;
                continue;
            }
            if !status.is_success() {
                return Err(FetchError::Status(status.as_u16()));
            }
            let body = response.into_body();
            if body
                .content_length()
                .is_some_and(|len| len > self.config.max_bytes)
            {
                return Err(FetchError::TooLarge(self.config.max_bytes));
            }
            return body
                .into_with_config()
                .limit(self.config.max_bytes)
                .read_to_vec()
                .map_err(|err| match from_ureq(err) {
                    FetchError::TooLarge(_) => FetchError::TooLarge(self.config.max_bytes),
                    other => other,
                });
        }
    }
}

/// Read the local image at `path`, at most `max_bytes`. Blocks: call it on
/// a background thread. Only reads (F-11).
pub fn read_local(path: &Path, max_bytes: u64) -> Result<Vec<u8>, FetchError> {
    let file = File::open(path).map_err(|err| FetchError::Other(err.to_string()))?;
    let mut bytes = Vec::new();
    // One byte more than the limit, to see a file that is too large.
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| FetchError::Other(err.to_string()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FetchError::TooLarge(max_bytes));
    }
    Ok(bytes)
}

/// `url` if its scheme is `http` or `https`, without user name, password
/// and fragment: credentials in a document must not go to a server.
fn clean_url(mut url: Url) -> Option<Url> {
    if !SCHEMES.contains(&url.scheme()) || url.host().is_none() {
        return None;
    }
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    url.set_fragment(None);
    Some(url)
}

/// The URL of a redirect from `from` to `location`: `http` or `https`, and
/// not `http` after `https`.
fn redirect_target(
    from: &Url,
    location: Option<&ureq::http::HeaderValue>,
) -> Result<Url, FetchError> {
    let location = location
        .and_then(|value| value.to_str().ok())
        .ok_or(FetchError::BadRedirect)?;
    let target = from
        .join(location)
        .ok()
        .and_then(clean_url)
        .ok_or(FetchError::BadRedirect)?;
    if from.scheme() == "https" && target.scheme() != "https" {
        return Err(FetchError::BadRedirect);
    }
    Ok(target)
}

fn from_ureq(err: ureq::Error) -> FetchError {
    match err {
        ureq::Error::Timeout(_) => FetchError::Timeout,
        ureq::Error::BodyExceedsLimit(limit) => FetchError::TooLarge(limit),
        ureq::Error::BadUri(_) => FetchError::BadUrl,
        ureq::Error::Other(inner) if inner.is::<LinkLocalOnly>() => FetchError::LinkLocal,
        other => FetchError::Other(other.to_string()),
    }
}

/// Whether `ip` is link-local: `169.254.0.0/16` or `fe80::/10`, also as an
/// IPv4-mapped IPv6 address. The cloud metadata services use these
/// addresses (owner decision on #59: block link-local only; loopback and
/// private addresses stay allowed, for local docs servers).
pub fn is_link_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_unicast_link_local() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_link_local())
        }
    }
}

/// The error of [`NoLinkLocal`] when a host has only link-local addresses.
#[derive(Debug, thiserror::Error)]
#[error("the host has only link-local addresses")]
struct LinkLocalOnly;

/// A resolver that drops link-local addresses. It runs for each
/// connection, after DNS, so a host name that points to such an address
/// is blocked too, also after a redirect.
#[derive(Debug, Default)]
struct NoLinkLocal {
    inner: DefaultResolver,
}

impl Resolver for NoLinkLocal {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let all = self.inner.resolve(uri, config, timeout)?;
        let mut allowed = self.empty();
        for addr in all
            .iter()
            .filter(|addr: &&SocketAddr| !is_link_local(addr.ip()))
        {
            allowed.push(*addr);
        }
        if allowed.is_empty() {
            tracing::info!("remote image blocked: link-local address");
            return Err(ureq::Error::Other(Box::new(LinkLocalOnly)));
        }
        Ok(allowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_local_addresses() {
        for ip in [
            "169.254.169.254",
            "169.254.0.1",
            "fe80::1",
            "::ffff:169.254.169.254",
        ] {
            assert!(is_link_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.0.0.1",
            "192.168.1.1",
            "::1",
            "8.8.8.8",
            "2001:db8::1",
        ] {
            assert!(!is_link_local(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn urls_lose_credentials_and_fragment() {
        let url = clean_url(Url::parse("https://user:pw@example.com/a.png#x").unwrap()).unwrap();
        assert_eq!(url.as_str(), "https://example.com/a.png");
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/a.png",
            "data:image/png,xx",
        ] {
            assert_eq!(clean_url(Url::parse(bad).unwrap()), None, "{bad}");
        }
    }

    #[test]
    fn redirects_cannot_go_down_to_http_or_to_other_schemes() {
        let from = Url::parse("https://example.com/a/b.png").unwrap();
        let value = |s: &'static str| ureq::http::HeaderValue::from_static(s);
        assert_eq!(
            redirect_target(&from, Some(&value("c.png")))
                .unwrap()
                .as_str(),
            "https://example.com/a/c.png"
        );
        for bad in [
            "http://example.com/c.png",
            "file:///etc/passwd",
            "javascript:x",
        ] {
            assert_eq!(
                redirect_target(&from, Some(&value(bad))),
                Err(FetchError::BadRedirect),
                "{bad}"
            );
        }
        assert_eq!(redirect_target(&from, None), Err(FetchError::BadRedirect));
        let plain = Url::parse("http://example.com/a.png").unwrap();
        assert!(redirect_target(&plain, Some(&value("https://example.com/b.png"))).is_ok());
    }

    #[test]
    fn a_link_local_literal_is_blocked_with_no_connection() {
        let fetcher = Fetcher::new(FetchConfig::new("test"));
        assert_eq!(
            fetcher.fetch("http://169.254.169.254/latest/meta-data/"),
            Err(FetchError::LinkLocal)
        );
        assert_eq!(
            fetcher.fetch("http://[fe80::1]/x.png"),
            Err(FetchError::LinkLocal)
        );
    }

    #[test]
    fn local_files_have_the_byte_limit() {
        let dir = std::env::temp_dir().join(format!("sprig-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.bin");
        std::fs::write(&path, [0u8; 10]).unwrap();
        assert_eq!(read_local(&path, 10).unwrap().len(), 10);
        assert_eq!(read_local(&path, 9), Err(FetchError::TooLarge(9)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
