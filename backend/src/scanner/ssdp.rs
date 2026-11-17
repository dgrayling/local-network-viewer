//! SSDP / UPnP discovery (M-SEARCH + device description fetch).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

use super::ports::http_client;
use crate::state::{Service, Shared, Source};

const INTERVAL: Duration = Duration::from_secs(60);
const LISTEN: Duration = Duration::from_secs(3);

const MSEARCH: &str = "M-SEARCH * HTTP/1.1\r\n\
HOST: 239.255.255.250:1900\r\n\
MAN: \"ssdp:discover\"\r\n\
MX: 2\r\n\
ST: ssdp:all\r\n\r\n";

pub async fn run(state: Shared) {
    loop {
        if let Err(e) = search(&state).await {
            tracing::debug!("ssdp search failed: {e}");
        }
        tokio::time::sleep(INTERVAL).await;
    }
}

#[derive(Debug, Default, Clone)]
pub struct SsdpResponse {
    pub location: Option<String>,
    pub server: Option<String>,
    pub st: Option<String>,
}

pub fn parse_response(text: &str) -> SsdpResponse {
    let mut r = SsdpResponse::default();
    for line in text.lines().skip(1) {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().to_string();
        match k.trim().to_ascii_uppercase().as_str() {
            "LOCATION" => r.location = Some(v),
            "SERVER" => r.server = Some(v),
            "ST" => r.st = Some(v),
            _ => {}
        }
    }
    r
}

fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    let v = xml[start..end].trim();
    (!v.is_empty()).then(|| v.replace("&amp;", "&"))
}

async fn search(state: &Shared) -> std::io::Result<()> {
    let sock = UdpSocket::bind((state.net.self_ip, 0)).await?;
    let target: SocketAddr = "239.255.255.250:1900".parse().unwrap();
    for _ in 0..2 {
        sock.send_to(MSEARCH.as_bytes(), target).await?;
    }

    // Collect one response per (ip, location).
    let mut found: HashMap<Ipv4Addr, Vec<SsdpResponse>> = HashMap::new();
    let deadline = tokio::time::Instant::now() + LISTEN;
    let mut buf = [0u8; 2048];
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
        let IpAddr::V4(ip) = from.ip() else { continue };
        if !state.in_subnet(ip) {
            continue;
        }
        let r = parse_response(&String::from_utf8_lossy(&buf[..n]));
        let list = found.entry(ip).or_default();
        if !list.iter().any(|x| x.location == r.location) {
            list.push(r);
        }
    }

    for (ip, responses) in found {
        let server = responses.iter().find_map(|r| r.server.clone());
        let mut friendly = None;
        let mut model = None;
        let mut port = 1900;
        for r in &responses {
            let Some(loc) = &r.location else { continue };
            if let Ok(u) = reqwest::Url::parse(loc) {
                port = u.port_or_known_default().unwrap_or(port);
            }
            if friendly.is_some() {
                continue;
            }
            if let Ok(resp) = http_client().get(loc).send().await
                && let Ok(xml) = resp.text().await {
                    friendly = xml_tag(&xml, "friendlyName");
                    let manu = xml_tag(&xml, "manufacturer");
                    let m = xml_tag(&xml, "modelName");
                    model = match (manu, m) {
                        (Some(a), Some(b)) if !b.starts_with(&a) => Some(format!("{a} {b}")),
                        (_, Some(b)) => Some(b),
                        (Some(a), None) => Some(a),
                        _ => None,
                    };
                }
        }
        let detail = [friendly.clone(), server.clone()].into_iter().flatten().collect::<Vec<_>>().join(" \u{00b7} ");
        state
            .update_host(ip, |h| {
                h.touch();
                if friendly.is_some() {
                    h.friendly_name = friendly;
                }
                if h.model.is_none() {
                    h.model = model;
                }
                h.upsert_service(Service {
                    port,
                    proto: "tcp",
                    name: "upnp".into(),
                    detail: (!detail.is_empty()).then_some(detail),
                    source: Source::Ssdp,
                });
            })
            .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssdp_headers() {
        let r = parse_response(
            "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.4.1:5000/rootDesc.xml\r\nSERVER: Linux/5.4 UPnP/1.1 MiniUPnPd/2.3\r\nST: upnp:rootdevice\r\n\r\n",
        );
        assert_eq!(r.location.as_deref(), Some("http://192.168.4.1:5000/rootDesc.xml"));
        assert_eq!(r.server.as_deref(), Some("Linux/5.4 UPnP/1.1 MiniUPnPd/2.3"));
        assert_eq!(r.st.as_deref(), Some("upnp:rootdevice"));
    }

    #[test]
    fn xml_tags() {
        let xml = "<device><friendlyName>Living Room TV</friendlyName><manufacturer>LG &amp; Co</manufacturer></device>";
        assert_eq!(xml_tag(xml, "friendlyName").as_deref(), Some("Living Room TV"));
        assert_eq!(xml_tag(xml, "manufacturer").as_deref(), Some("LG & Co"));
        assert_eq!(xml_tag(xml, "modelName"), None);
    }
}
