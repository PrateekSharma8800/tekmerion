//! The one way this crate reaches the network, so tests can fake it.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;

use crate::text::allowed;

/// Larger downloads are refused. Papers are far smaller than this.
const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

pub struct Page {
    pub status: u16,
    /// Lower case, empty when the server sent none.
    pub content_type: String,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
}

pub trait Fetch: Send + Sync {
    /// `Err` means no answer arrived at all.
    fn get(&self, url: &str) -> impl Future<Output = Result<Page, String>> + Send;
}

pub struct Web(reqwest::Client);

impl Web {
    pub fn new() -> Result<Self, String> {
        reqwest::Client::builder()
            .user_agent("tekmerion/0.1 (https://github.com/PrateekSharma8800/tekmerion)")
            .timeout(Duration::from_secs(30))
            .dns_resolver(Arc::new(PublicOnly))
            // A page may not send us on to an address on our own network.
            .redirect(Policy::custom(|to| {
                if to.previous().len() >= MAX_REDIRECTS || !allowed(to.url().as_str()) {
                    to.stop()
                } else {
                    to.follow()
                }
            }))
            .build()
            .map(Self)
            .map_err(|e| e.to_string())
    }
}

/// Any name can point at an address on our own network, so what it points at is
/// checked too. Redirects come through here as well.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|a| is_public(a.ip())).collect();
            if public.is_empty() {
                return Err("not a public web address".into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            let inside = |high: u16, low: u16| {
                let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
                is_public(Ipv4Addr::new(a, b, c, d).into())
            };
            match s {
                // Forms that carry an IPv4 address. Mobile networks use the second.
                [0, 0, 0, 0, 0, 0xffff, high, low] => inside(high, low),
                [0x64, 0xff9b, 0, 0, 0, 0, high, low] => inside(high, low),
                [0x2002, high, low, ..] => inside(high, low),
                // Everything public so far starts with 2 or 3.
                _ => s[0] & 0xe000 == 0x2000 && !(s[0] == 0x2001 && s[1] == 0xdb8),
            }
        }
    }
}

impl Fetch for Web {
    async fn get(&self, url: &str) -> Result<Page, String> {
        // Errors drop the address, because it can carry an API key.
        let fail = |e: reqwest::Error| e.without_url().to_string();
        let mut reply = self.0.get(url).send().await.map_err(fail)?;
        let header = |name: &str| {
            reply
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let content_type = header("content-type").unwrap_or_default().to_lowercase();
        let retry_after = header("retry-after")
            .and_then(|v| v.parse().ok())
            .map(Duration::from_secs);
        let status = reply.status().as_u16();
        let mut body = Vec::new();
        while let Some(chunk) = reply.chunk().await.map_err(fail)? {
            if body.len() + chunk.len() > MAX_BYTES {
                return Err("the page is too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Page {
            status,
            content_type,
            retry_after,
            body,
        })
    }
}

/// Percent-encodes one value for a query or a path.
pub(crate) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_opened() {
        for ip in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "::",
            "fd12::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "64:ff9b::a00:5",
            "2002:7f00:1::",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn a_name_for_our_own_computer_is_not_looked_up() {
        let web = Web::new().unwrap();
        assert!(web.get("http://localhost:1/").await.is_err());
        let found = PublicOnly.resolve("localhost".parse().unwrap()).await;
        let why = found.err().unwrap().to_string();
        assert_eq!(why, "not a public web address");
    }
}
