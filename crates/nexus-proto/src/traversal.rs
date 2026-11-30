//! Allowlisted session traversal hints. Media keys and arbitrary configuration are discarded.
use crate::models::IceCandidatePayload;
use serde_json::Value;
use std::net::{IpAddr, SocketAddr};

/// Never serialize or Debug these addresses into public diagnostics.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct SessionTraversal {
    pub stun_servers: Vec<String>,
    pub console_endpoints: Vec<SocketAddr>,
}
impl SessionTraversal {
    pub fn from_configuration(value: &Value) -> Self {
        let mut hints = Self::default();
        let sd = &value["serverDetails"];
        if let Some(servers) = sd["stunServerAddresses"].as_array() {
            for server in servers.iter().take(32).filter_map(Value::as_str) {
                if valid_stun_url(server) && !hints.stun_servers.iter().any(|s| s == server) {
                    hints.stun_servers.push(server.to_owned());
                    if hints.stun_servers.len() == 4 {
                        break;
                    }
                }
            }
        }
        for (address, port) in [
            ("ipV4Address", "ipV4Port"),
            ("ipV6Address", "ipV6Port"),
            ("ipAddress", "port"),
        ] {
            let Some(text) = sd[address].as_str().filter(|s| s.len() <= 64) else {
                continue;
            };
            let text = text
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(text);
            let Ok(ip) = text.parse::<IpAddr>() else {
                continue;
            };
            if ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() {
                continue;
            }
            let port = sd[port]
                .as_u64()
                .and_then(|p| u16::try_from(p).ok())
                .or_else(|| sd[port].as_str().and_then(|p| p.parse::<u16>().ok()));
            if let Some(port) = port.filter(|p| *p != 0) {
                let endpoint = SocketAddr::new(ip, port);
                if !hints.console_endpoints.contains(&endpoint) {
                    hints.console_endpoints.push(endpoint);
                }
            }
        }
        hints
    }

    /// Add service-advertised alternatives without replacing the original ICE list.
    /// Match actual negotiated media sections instead of assuming an SDP mid of `0`.
    pub fn supplement_candidates(&self, candidates: &mut Vec<IceCandidatePayload>) -> usize {
        let sections: Vec<_> = candidates
            .iter()
            .map(|c| (c.sdp_mid.clone(), c.sdp_mline_index))
            .take(16)
            .collect();
        let mut added = 0;
        for (mid, index) in sections {
            for endpoint in &self.console_endpoints {
                let exists = candidates.iter().any(|c| {
                    let p: Vec<_> = c.candidate.split_ascii_whitespace().collect();
                    c.sdp_mid == mid
                        && c.sdp_mline_index == index
                        && p.len() >= 8
                        && p[2].eq_ignore_ascii_case("udp")
                        && p[4].parse::<IpAddr>().ok() == Some(endpoint.ip())
                        && p[5].parse::<u16>().ok() == Some(endpoint.port())
                });
                if !exists {
                    candidates.push(IceCandidatePayload {
                        candidate: format!(
                            "candidate:nexus{added} 1 UDP 1 {} {} typ host",
                            endpoint.ip(),
                            endpoint.port()
                        ),
                        sdp_mid: mid.clone(),
                        sdp_mline_index: index,
                        ..Default::default()
                    });
                    added += 1;
                }
            }
        }
        added
    }
}

/// Only unauthenticated STUN over UDP is supported here; never accept TURN credentials,
/// userinfo, paths, fragments or arbitrary URL schemes from a configuration envelope.
pub fn valid_stun_url(value: &str) -> bool {
    if value.len() > 255 || !value.is_ascii() {
        return false;
    }
    let Some(authority) = value.strip_prefix("stun:") else {
        return false;
    };
    if authority.ends_with(':')
        || authority.is_empty()
        || authority
            .bytes()
            .any(|b| !(b.is_ascii_alphanumeric() || b".-:[]".contains(&b)))
    {
        return false;
    }
    let Ok(url) = url::Url::parse(&format!("http://{authority}")) else {
        return false;
    };
    url.host_str().is_some_and(|h| !h.is_empty())
        && url.port() != Some(0)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn allowlists_bounds_and_drops_secrets_and_invalid_endpoints() {
        let hints = SessionTraversal::from_configuration(&json!({"serverDetails": {
            "stunServerAddresses": ["stun:example.test:3478", "stun:example.test:3478", "turn:user:password@example.test", "stun:host:0", "stun:host/path", "stun:[2001:db8::1]:3478"],
            "ipV4Address":"192.0.2.1", "ipV4Port":"9002",
            "ipV6Address":"[2001:db8::2]", "ipV6Port":12345,
            "ipAddress":"127.0.0.1", "port":9002,
            "srtp":{"key":"must-never-be-retained"}
        }}));
        assert_eq!(
            hints.stun_servers,
            ["stun:example.test:3478", "stun:[2001:db8::1]:3478"]
        );
        assert_eq!(hints.console_endpoints.len(), 2);
        let hints = SessionTraversal::from_configuration(
            &json!({"serverDetails":{"stunServerAddresses": (0..100).map(|n| format!("stun:host{n}:3478")).collect::<Vec<_>>()}}),
        );
        assert_eq!(hints.stun_servers.len(), 4);
        assert!(
            SessionTraversal::from_configuration(&json!({}))
                .stun_servers
                .is_empty()
        );
    }
    #[test]
    fn candidates_preserve_sections_originals_and_dedupe_endpoints() {
        let hints = SessionTraversal::from_configuration(
            &json!({"serverDetails":{"ipV4Address":"192.0.2.1","ipV4Port":9002}}),
        );
        let mut c = vec![IceCandidatePayload {
            candidate: "candidate:a 1 UDP 1 10.0.0.2 1234 typ host".into(),
            sdp_mid: "video".into(),
            sdp_mline_index: 2,
            ..Default::default()
        }];
        let original = c[0].clone();
        assert_eq!(hints.supplement_candidates(&mut c), 1);
        assert_eq!(c[0], original);
        assert_eq!(c[1].sdp_mid, "video");
        assert_eq!(c[1].sdp_mline_index, 2);
        assert_eq!(hints.supplement_candidates(&mut c), 0);
    }
}
