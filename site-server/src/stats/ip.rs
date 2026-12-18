//! Who sent a beacon: the address behind the rate limit, the visitor's hash and the country.
//!
//! Any client can send `X-Forwarded-For`, `X-Real-IP`, `CF-Connecting-IP` and `CF-IPCountry`
//! (Caddy passes the last three on as they came), so a header is believed only from a hop known to
//! set it. `CLIENT_IP` says how the server is reached:
//! - `auto` (the default): a public peer is the client itself, and these headers are ignored. A
//!   peer on this host or network is a proxy (Caddy): the client is the last `X-Forwarded-For`
//!   entry, which that proxy added (see `forwarded`). When the client found so is one of
//!   Cloudflare's addresses, Cloudflare is in front: `CF-Connecting-IP` and `CF-IPCountry` are
//!   its. `X-Real-IP` is never believed.
//! - `cloudflare`: always behind Cloudflare: its headers are believed from any peer.
//! - `proxy`: always behind a proxy that sets `X-Forwarded-For`; Cloudflare's headers never.
//! - `direct`: the peer only.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use axum::http::HeaderMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Auto,
    Cloudflare,
    Proxy,
    Direct,
}

impl Mode {
    /// The value of `CLIENT_IP`; not set or empty is `auto`.
    pub fn parse(v: Option<&str>) -> Result<Self, String> {
        match v.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            None | Some("" | "auto") => Ok(Self::Auto),
            Some("cloudflare") => Ok(Self::Cloudflare),
            Some("proxy") => Ok(Self::Proxy),
            Some("direct") => Ok(Self::Direct),
            Some(other) => Err(format!("invalid CLIENT_IP: {other} (auto, cloudflare, proxy or direct)")),
        }
    }
}

/// The client's address, and whether Cloudflare's headers (the country) speak for it.
#[derive(Debug, PartialEq, Eq)]
pub struct Client {
    pub ip: Option<IpAddr>,
    pub cloudflare: bool,
}

/// `peer` is the address that connected; `None` only for requests made in the process (the
/// router's tests), which are taken as coming through a proxy on this host.
pub fn client(mode: Mode, headers: &HeaderMap, peer: Option<SocketAddr>) -> Client {
    let peer = peer.map(|p| p.ip().to_canonical());
    let behind = || forwarded(headers).or(peer);
    let cf = || headers.get("cf-connecting-ip").and_then(|v| v.to_str().ok()).and_then(parse);
    match mode {
        Mode::Direct => Client { ip: peer, cloudflare: false },
        Mode::Proxy => Client { ip: behind(), cloudflare: false },
        Mode::Cloudflare => Client { ip: cf().or_else(behind), cloudflare: true },
        Mode::Auto => {
            let hop = match peer {
                Some(p) if !local(p) => Some(p),
                _ => behind(),
            };
            match (hop, cf()) {
                (Some(h), Some(ip)) if cloudflare(h) => Client { ip: Some(ip), cloudflare: true },
                _ => Client { ip: hop, cloudflare: false },
            }
        }
    }
}

/// The client as the proxies in front saw it. Each proxy adds the address it was reached from at
/// the end of `X-Forwarded-For`; what comes before that is the client's to write. So the entries
/// are read from the end: past the proxies on this network (a host's nginx before Caddy) to the
/// first public address; when all are local, the farthest of them.
fn forwarded(headers: &HeaderMap) -> Option<IpAddr> {
    let entries: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .collect();
    let mut last_local = None;
    for e in entries.iter().rev() {
        let Some(ip) = parse(e) else { break };
        if !local(ip) {
            return Some(ip);
        }
        last_local = Some(ip);
    }
    last_local
}

/// `203.0.113.7`, `2001:db8::1`, `[2001:db8::1]`, with or without a port.
fn parse(s: &str) -> Option<IpAddr> {
    let s = s.trim();
    let ip = s
        .parse::<IpAddr>()
        .ok()
        .or_else(|| s.parse::<SocketAddr>().ok().map(|a| a.ip()))
        .or_else(|| s.strip_prefix('[')?.strip_suffix(']')?.parse().ok())?;
    Some(ip.to_canonical())
}

/// On this host or a private network: only a proxy of one's own connects from there.
fn local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            // 100.64.0.0/10: carrier-grade NAT and Tailscale-like overlays
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified() || (a == 100 && b & 0xc0 == 64)
        }
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Cloudflare's addresses, from https://www.cloudflare.com/ips-v4 and https://www.cloudflare.com/ips-v6
/// (as of December 2026). Should they add one, visits through it count under the edge's address
/// until it is added here; `CLIENT_IP=cloudflare` does not need the list.
const CLOUDFLARE_V4: [(Ipv4Addr, u32); 15] = [
    (Ipv4Addr::new(173, 245, 48, 0), 20),
    (Ipv4Addr::new(103, 21, 244, 0), 22),
    (Ipv4Addr::new(103, 22, 200, 0), 22),
    (Ipv4Addr::new(103, 31, 4, 0), 22),
    (Ipv4Addr::new(141, 101, 64, 0), 18),
    (Ipv4Addr::new(108, 162, 192, 0), 18),
    (Ipv4Addr::new(190, 93, 240, 0), 20),
    (Ipv4Addr::new(188, 114, 96, 0), 20),
    (Ipv4Addr::new(197, 234, 240, 0), 22),
    (Ipv4Addr::new(198, 41, 128, 0), 17),
    (Ipv4Addr::new(162, 158, 0, 0), 15),
    (Ipv4Addr::new(104, 16, 0, 0), 13),
    (Ipv4Addr::new(104, 24, 0, 0), 14),
    (Ipv4Addr::new(172, 64, 0, 0), 13),
    (Ipv4Addr::new(131, 0, 72, 0), 22),
];
const CLOUDFLARE_V6: [(Ipv6Addr, u32); 7] = [
    (Ipv6Addr::new(0x2400, 0xcb00, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2803, 0xf800, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2405, 0xb500, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2405, 0x8100, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x2a06, 0x98c0, 0, 0, 0, 0, 0, 0), 29),
    (Ipv6Addr::new(0x2c0f, 0xf248, 0, 0, 0, 0, 0, 0), 32),
];

fn cloudflare(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let a = u32::from(v4);
            CLOUDFLARE_V4.iter().any(|(net, len)| a >> (32 - len) == u32::from(*net) >> (32 - len))
        }
        IpAddr::V6(v6) => {
            let a = u128::from(v6);
            CLOUDFLARE_V6.iter().any(|(net, len)| a >> (128 - len) == u128::from(*net) >> (128 - len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, v.parse().unwrap());
        }
        h
    }

    fn peer(s: &str) -> Option<SocketAddr> {
        Some(SocketAddr::new(s.parse().unwrap(), 50_000))
    }

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    const FORGED: [(&str, &str); 4] = [
        ("cf-connecting-ip", "1.1.1.1"),
        ("x-real-ip", "2.2.2.2"),
        ("x-forwarded-for", "3.3.3.3"),
        ("cf-ipcountry", "VA"),
    ];

    #[test]
    fn a_public_peer_is_the_client() {
        let c = client(Mode::Auto, &headers(&FORGED), peer("198.51.100.7"));
        assert_eq!(c, Client { ip: ip("198.51.100.7"), cloudflare: false });
        // IPv4 written as IPv6 by a dual-stack socket
        assert_eq!(client(Mode::Auto, &headers(&FORGED), peer("::ffff:198.51.100.7")).ip, ip("198.51.100.7"));
    }

    #[test]
    fn behind_a_proxy_the_last_forwarded_entry_counts() {
        // Caddy in Docker: it set X-Forwarded-For to the address that reached it
        let h = headers(&[("x-forwarded-for", "198.51.100.7"), ("x-real-ip", "2.2.2.2")]);
        assert_eq!(client(Mode::Auto, &h, peer("172.18.0.3")), Client { ip: ip("198.51.100.7"), cloudflare: false });
        // Caddy that keeps what came in: the client's own entries come first and prove nothing
        let h = headers(&[("x-forwarded-for", "3.3.3.3, 198.51.100.7")]);
        assert_eq!(client(Mode::Auto, &h, peer("127.0.0.1")).ip, ip("198.51.100.7"));
        // a proxy of the host before Caddy
        let h = headers(&[("x-forwarded-for", "3.3.3.3, 198.51.100.7, 172.17.0.1")]);
        assert_eq!(client(Mode::Auto, &h, peer("172.18.0.3")).ip, ip("198.51.100.7"));
        // two headers are one list
        let h = headers(&[("x-forwarded-for", "3.3.3.3"), ("x-forwarded-for", "[2001:db8::7]:443")]);
        assert_eq!(client(Mode::Auto, &h, peer("::1")).ip, ip("2001:db8::7"));
        // someone on the local network, and no header at all
        assert_eq!(client(Mode::Auto, &headers(&[("x-forwarded-for", "192.168.1.5")]), peer("10.0.0.2")).ip, ip("192.168.1.5"));
        assert_eq!(client(Mode::Auto, &HeaderMap::new(), peer("10.0.0.2")).ip, ip("10.0.0.2"));
        // made in the process: as through a proxy here
        assert_eq!(client(Mode::Auto, &headers(&[("x-forwarded-for", "198.51.100.7")]), None).ip, ip("198.51.100.7"));
    }

    #[test]
    fn cloudflare_is_believed_only_from_its_addresses() {
        let cf = [("cf-connecting-ip", "203.0.113.9"), ("cf-ipcountry", "DE")];
        // Cloudflare → Caddy → here
        let mut h = headers(&cf);
        h.append("x-forwarded-for", "172.70.1.2".parse().unwrap());
        assert_eq!(client(Mode::Auto, &h, peer("172.18.0.3")), Client { ip: ip("203.0.113.9"), cloudflare: true });
        // Cloudflare straight to here, over IPv6
        assert_eq!(client(Mode::Auto, &headers(&cf), peer("2a06:98c1::5")), Client { ip: ip("203.0.113.9"), cloudflare: true });
        // anyone else sending the same headers
        let mut h = headers(&cf);
        h.append("x-forwarded-for", "198.51.100.7".parse().unwrap());
        assert_eq!(client(Mode::Auto, &h, peer("172.18.0.3")), Client { ip: ip("198.51.100.7"), cloudflare: false });
        assert_eq!(client(Mode::Auto, &headers(&cf), peer("198.51.100.7")), Client { ip: ip("198.51.100.7"), cloudflare: false });
        // the edges of the ranges
        assert!(cloudflare("104.16.0.0".parse().unwrap()) && cloudflare("104.23.255.255".parse().unwrap()));
        assert!(!cloudflare("104.15.255.255".parse().unwrap()) && !cloudflare("104.28.0.0".parse().unwrap()));
        assert!(cloudflare("2a06:98c7:ffff::1".parse().unwrap()) && !cloudflare("2a06:98c8::1".parse().unwrap()));
    }

    #[test]
    fn modes() {
        let h = headers(&FORGED);
        assert_eq!(client(Mode::Direct, &h, peer("172.18.0.3")), Client { ip: ip("172.18.0.3"), cloudflare: false });
        assert_eq!(client(Mode::Direct, &h, None).ip, None);
        assert_eq!(client(Mode::Proxy, &h, peer("198.51.100.7")), Client { ip: ip("3.3.3.3"), cloudflare: false });
        assert_eq!(client(Mode::Cloudflare, &h, peer("198.51.100.7")), Client { ip: ip("1.1.1.1"), cloudflare: true });
        let h = headers(&[("x-forwarded-for", "3.3.3.3")]);
        assert_eq!(client(Mode::Cloudflare, &h, peer("172.18.0.3")).ip, ip("3.3.3.3"));
        assert_eq!(Mode::parse(None), Ok(Mode::Auto));
        assert_eq!(Mode::parse(Some(" Cloudflare ")), Ok(Mode::Cloudflare));
        assert!(Mode::parse(Some("trust-me")).is_err());
    }
}
