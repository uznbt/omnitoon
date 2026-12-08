//! DNS resolution with a DNS-over-HTTPS fallback for Komiku hosts.
//!
//! Lookups that fail on the system resolver are retried through Cloudflare's
//! DoH JSON API. The custom resolver plugs this behaviour into reqwest.

use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;

/// Resolver used by every HTTP client. System resolution is attempted first;
/// only Komiku hosts fall back to DoH.
#[derive(Debug, Default)]
pub struct DohFallbackResolver;

impl Resolve for DohFallbackResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str().to_string();
            match tokio::net::lookup_host((host.as_str(), 0)).await {
                Ok(addrs) => {
                    let addrs: Vec<SocketAddr> = addrs.collect();
                    Ok(Box::new(addrs.into_iter()) as Addrs)
                }
                Err(err) => {
                    if !host.to_ascii_lowercase().contains("komiku") {
                        return Err(Box::new(err) as BoxError);
                    }
                    match resolve_via_doh(&host).await {
                        Some(addrs) => Ok(Box::new(addrs.into_iter()) as Addrs),
                        None => {
                            eprintln!("[DNS] DoH fallback gagal untuk {host}: {err}");
                            Err(Box::new(err) as BoxError)
                        }
                    }
                }
            }
        })
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

fn doh_client() -> Option<&'static reqwest::Client> {
    static CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .danger_accept_invalid_certs(true)
                .timeout(Duration::from_secs(5))
                .build()
                .ok()
        })
        .as_ref()
}

/// Query DoH JSON endpoints for A records. The raw-IP Cloudflare endpoint is
/// tried first; hostname endpoints follow because some networks block direct
/// access to 1.1.1.1.
const DOH_ENDPOINTS: &[&str] = &[
    "https://1.1.1.1/dns-query",
    "https://cloudflare-dns.com/dns-query",
    "https://dns.google/resolve",
];

async fn resolve_via_doh(host: &str) -> Option<Vec<SocketAddr>> {
    let client = doh_client()?;
    for &endpoint in DOH_ENDPOINTS {
        if let Some(addrs) = query_doh(client, endpoint, host).await {
            if !addrs.is_empty() {
                return Some(addrs);
            }
        }
    }
    None
}

async fn query_doh(
    client: &reqwest::Client,
    endpoint: &str,
    host: &str,
) -> Option<Vec<SocketAddr>> {
    let response = client
        .get(endpoint)
        .query(&[("name", host), ("type", "A")])
        .header("accept", "application/dns-json")
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let data: Value = response.json().await.ok()?;
    let addrs = parse_doh_response(&data);
    if addrs.is_empty() { None } else { Some(addrs) }
}

fn parse_doh_response(data: &Value) -> Vec<SocketAddr> {
    let Some(answers) = data.get("Answer").and_then(Value::as_array) else {
        return Vec::new();
    };
    answers
        .iter()
        .filter(|answer| answer.get("type").and_then(Value::as_u64) == Some(1))
        .filter_map(|answer| answer.get("data").and_then(Value::as_str))
        .filter_map(|ip| ip.parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_doh_a_records() {
        let data: Value = serde_json::json!({
            "Status": 0,
            "Answer": [
                {"name": "thumbnail.komiku.org", "type": 1, "data": "104.21.1.1"},
                {"name": "thumbnail.komiku.org", "type": 5, "data": "alias.example"},
                {"name": "thumbnail.komiku.org", "type": 1, "data": "172.67.2.2"}
            ]
        });
        let addrs = parse_doh_response(&data);
        assert_eq!(addrs.len(), 2);
        assert_eq!(addrs[0].ip().to_string(), "104.21.1.1");
        assert_eq!(addrs[1].ip().to_string(), "172.67.2.2");
        assert!(addrs.iter().all(|addr| addr.port() == 0));
    }

    #[test]
    fn ignores_missing_or_malformed_answers() {
        assert!(parse_doh_response(&serde_json::json!({})).is_empty());
        assert!(
            parse_doh_response(&serde_json::json!({
                "Answer": [{"type": 1, "data": "not-an-ip"}]
            }))
            .is_empty()
        );
    }

    #[tokio::test]
    #[ignore = "requires network access"]
    async fn doh_resolves_komiku_host() {
        let addrs = resolve_via_doh("thumbnail.komiku.org").await;
        let addrs = addrs.expect("DoH should return at least one A record");
        assert!(addrs.iter().all(|addr| addr.ip().is_ipv4()));
    }
}
