//! Shared network security & SSRF protection primitives.
//! Single source of truth for URL validation, public IP filtering (IPv4 + IPv6),
//! and DNS-pinned HTTP clients used across public JSON feeds, MCP sources, and News RSS.
use reqwest::{Client, Url};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadCappedError {
    Interrupted,
    TooLarge,
}

/// Reads an HTTP response body incrementally up to `max` bytes so remote hosts
/// cannot exhaust memory before size checks run.
pub async fn read_capped(
    res: &mut reqwest::Response,
    max: usize,
) -> std::result::Result<Vec<u8>, ReadCappedError> {
    if res.content_length().is_some_and(|len| len > max as u64) {
        return Err(ReadCappedError::TooLarge);
    }
    let mut buf = Vec::new();
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|_| ReadCappedError::Interrupted)?
    {
        if buf.len().saturating_add(chunk.len()) > max {
            return Err(ReadCappedError::TooLarge);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

#[derive(Clone, Copy)]
pub struct UrlPolicy {
    pub allow_loopback: bool,
    pub allow_query: bool,
    pub allow_custom_port: bool,
}

impl UrlPolicy {
    pub const PUBLIC_HTTPS_STRICT: Self = Self {
        allow_loopback: false,
        allow_query: false,
        allow_custom_port: false,
    };

    pub const PUBLIC_HTTPS_FEED: Self = Self {
        allow_loopback: false,
        allow_query: true,
        allow_custom_port: true,
    };

    pub const MCP_STREAMABLE_HTTP: Self = Self {
        allow_loopback: true,
        allow_query: true,
        allow_custom_port: true,
    };
}

pub fn is_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]" | "::1"
    )
}

pub fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !matches!(
            ip.octets(),
            [0 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [192, 0, 0, _]
                | [192, 88, 99, _]
                | [198, 18..=19, ..]
        )
}

pub fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let seg0 = ip.segments()[0];
    if (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80 {
        return false;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    true
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

/// Validates a URL according to `policy` and returns `(parsed_url, is_external)`.
pub fn validate_url(raw: &str, policy: UrlPolicy) -> Result<(Url, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 || trimmed.bytes().any(|b| b <= 32 || b == 127) {
        return Err("error.urlRequired".into());
    }
    let url = Url::parse(trimmed).map_err(|_| "error.urlFormat")?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("error.urlCredentials".into());
    }
    if !policy.allow_query && url.query().is_some() {
        return Err("error.urlNoQuery".into());
    }
    let host = url.host_str().ok_or("error.urlHostMissing")?;

    if is_loopback_host(host) {
        if !policy.allow_loopback {
            return Err("error.urlPrivateHost".into());
        }
        if !matches!(url.scheme(), "http" | "https") {
            return Err("error.urlLoopbackScheme".into());
        }
        return Ok((url, false));
    }

    if url.scheme() != "https" {
        return Err("error.urlHttpsOnly".into());
    }
    if !policy.allow_custom_port && url.port().is_some() {
        return Err("error.urlStandardPort".into());
    }

    // Reject raw private/non-public IP literals immediately.
    let bare_host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare_host.parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err("error.urlPrivateHost".into());
        }
    } else {
        let lower = host.to_ascii_lowercase();
        if !lower.contains('.') || lower.ends_with(".local") || lower.ends_with(".internal") {
            return Err("error.urlPublicDomain".into());
        }
    }

    Ok((url, true))
}

pub fn validate_public_https_url(raw: &str) -> Result<String> {
    let (url, _) = validate_url(raw, UrlPolicy::PUBLIC_HTTPS_FEED)?;
    Ok(url.to_string())
}

/// Builds a `reqwest::Client` that pins DNS resolution for external hosts to verified
/// public IPs only (preventing DNS-rebinding SSRF) and disables redirects.
pub async fn pinned_client(
    url: &Url,
    external: bool,
    timeout: Duration,
    user_agent: &str,
) -> Result<Client> {
    let mut builder = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .user_agent(user_agent);
    if external {
        let host = url
            .host_str()
            .ok_or("error.urlHostMissing")?
            .trim_start_matches('[')
            .trim_end_matches(']');
        let port = url.port_or_known_default().unwrap_or(443);
        let addrs: Vec<SocketAddr> = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host, port)),
        )
        .await
        .map_err(|_| "error.dnsTimeout")?
        .map_err(|_| "error.dnsFailed")?
        .filter(|a| is_public_ip(a.ip()))
        .collect();
        if addrs.is_empty() {
            return Err("error.dnsPrivateIp".into());
        }
        builder = builder.resolve_to_addrs(host, &addrs);
    }
    builder.build().map_err(|_| "error.httpClientInit".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_ssrf_and_policy_boundaries() {
        assert!(validate_public_https_url("http://example.com/rss").is_err());
        assert!(validate_public_https_url("https://127.0.0.1/rss").is_err());
        assert!(validate_public_https_url("https://192.168.1.5/rss").is_err());
        assert!(validate_public_https_url("https://172.16.0.1/rss").is_err());
        assert!(validate_public_https_url("https://[::1]/rss").is_err());
        assert!(validate_public_https_url("https://service.internal/rss").is_err());
        assert!(validate_public_https_url("https://feeds.reuters.com/finance").is_ok());

        assert!(validate_url("https://example.com/a?x=1", UrlPolicy::PUBLIC_HTTPS_STRICT).is_err());
        assert!(
            validate_url("http://127.0.0.1:8787/mcp", UrlPolicy::MCP_STREAMABLE_HTTP)
                .is_ok_and(|(_, ext)| !ext)
        );
        assert!(validate_url(
            "https://mcp.example.com/mcp",
            UrlPolicy::MCP_STREAMABLE_HTTP
        )
        .is_ok_and(|(_, ext)| ext));
    }

    #[tokio::test]
    async fn read_capped_stops_when_body_exceeds_limit() {
        let mut small =
            reqwest::Response::from(http::Response::builder().status(200).body("ok").unwrap());
        assert_eq!(read_capped(&mut small, 8).await, Ok(b"ok".to_vec()));

        let mut large = reqwest::Response::from(
            http::Response::builder()
                .status(200)
                .body("0123456789abcdef")
                .unwrap(),
        );
        assert_eq!(
            read_capped(&mut large, 8).await,
            Err(ReadCappedError::TooLarge)
        );
    }
}
