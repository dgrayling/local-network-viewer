//! Host enrichment: MAC vendor lookup, reverse DNS and device classification.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::OnceLock;

use crate::state::{Host, Shared, Source};

static OUI_TSV: &str = include_str!("../../data/oui.tsv");

fn oui_table() -> &'static HashMap<u32, &'static str> {
    static TABLE: OnceLock<HashMap<u32, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| {
        OUI_TSV
            .lines()
            .filter_map(|l| {
                let (hex, name) = l.split_once('\t')?;
                Some((u32::from_str_radix(hex, 16).ok()?, name))
            })
            .collect()
    })
}

/// Normalise a MAC like `0:1a:2b:3:4:5` (macOS `arp` style) to `00:1a:2b:03:04:05`.
pub fn normalize_mac(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut out = Vec::with_capacity(6);
    for p in parts {
        let b = u8::from_str_radix(p, 16).ok()?;
        out.push(format!("{b:02x}"));
    }
    Some(out.join(":"))
}

fn mac_bytes(mac: &str) -> Option<[u8; 6]> {
    let mut b = [0u8; 6];
    let mut it = mac.split(':');
    for slot in b.iter_mut() {
        *slot = u8::from_str_radix(it.next()?, 16).ok()?;
    }
    Some(b)
}

pub fn vendor_for_mac(mac: &str) -> Option<String> {
    let b = mac_bytes(mac)?;
    if b[0] & 0x02 != 0 {
        // Locally administered bit: phones/laptops with MAC randomisation.
        return Some("Private (randomized MAC)".into());
    }
    let key = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
    oui_table().get(&key).map(|s| s.to_string())
}

/// Reverse DNS lookup (runs the blocking resolver on a worker thread).
pub async fn reverse_dns(state: Shared, ip: Ipv4Addr) {
    let name = tokio::task::spawn_blocking(move || dns_lookup::lookup_addr(&IpAddr::V4(ip)).ok())
        .await
        .ok()
        .flatten()
        .filter(|n| n.parse::<IpAddr>().is_err());
    state
        .update_host(ip, |h| {
            h.rdns_done = true;
            if let Some(n) = name {
                h.hostname = Some(n.trim_end_matches('.').to_string());
            }
        })
        .await;
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Best-effort guess at what kind of device this is.
pub fn classify(h: &Host) -> &'static str {
    if h.is_gateway {
        return "router";
    }
    if h.is_self {
        return "computer";
    }
    let ports: Vec<u16> = h.services.iter().filter(|s| s.source == Source::Probe).map(|s| s.port).collect();
    let has_port = |p: u16| ports.contains(&p);
    let mdns: Vec<&str> = h.services.iter().filter(|s| s.source == Source::Mdns).map(|s| s.name.as_str()).collect();
    let has_mdns = |t: &str| mdns.iter().any(|m| m.starts_with(t));
    let vendor = h.vendor.as_deref().unwrap_or("").to_lowercase();
    let names = format!(
        "{} {} {} {}",
        h.hostname.as_deref().unwrap_or(""),
        h.mdns_name.as_deref().unwrap_or(""),
        h.friendly_name.as_deref().unwrap_or(""),
        h.model.as_deref().unwrap_or("")
    )
    .to_lowercase();

    if has_mdns("_ipp") || has_mdns("_printer") || has_mdns("_pdl-datastream") || has_port(9100) || has_port(631)
        || has_any(&vendor, &["brother", "canon", "epson", "lexmark", "kyocera", "xerox"])
        || has_any(&names, &["printer", "laserjet", "officejet", "deskjet"])
    {
        return "printer";
    }
    if has_any(&names, &["iphone", "ipad", "android", "pixel", "galaxy", "oneplus", "phone"]) || has_port(62078) {
        return "phone";
    }
    if has_any(&vendor, &["synology", "qnap", "western digital", "buffalo"]) || has_any(&names, &["nas", "diskstation"]) {
        return "nas";
    }
    if has_mdns("_googlecast") || has_mdns("_airplay") || has_mdns("_raop") || has_mdns("_spotify-connect")
        || has_mdns("_sonos") || has_port(8008) || has_port(8009) || has_port(1400)
        || has_any(&vendor, &["roku", "sonos", "vizio", "tcl", "hisense", "lg electronics", "samsung electronics"])
        || has_any(&names, &["tv", "chromecast", "roku", "sonos", "speaker", "homepod", "apple-tv", "appletv", "shield"])
    {
        // Macs also advertise _airplay/_raop; prefer "computer" when they look like one.
        if !(has_port(22) || has_port(445) || has_mdns("_ssh") || has_mdns("_smb") || names.contains("macbook")) {
            return "media";
        }
    }
    if has_mdns("_hap") || has_mdns("_matter") || has_port(1883)
        || has_any(&vendor, &[
            "espressif", "tuya", "shelly", "signify", "philips lighting", "nest", "ecobee", "ring", "wyze", "ikea",
            "amazon", "google", "tp-link", "lifx", "belkin",
        ])
    {
        return "iot";
    }
    if has_port(22) || has_port(445) || has_port(3389) || has_port(548) || has_port(5900)
        || has_mdns("_ssh") || has_mdns("_smb") || has_mdns("_sftp") || has_mdns("_workstation")
        || has_mdns("_companion-link") || has_mdns("_rdlink")
        || has_any(&names, &["macbook", "imac", "mac-mini", "macmini", "desktop", "laptop", "pc"])
    {
        return "computer";
    }
    if h.services.iter().any(|s| s.source == Source::Probe) {
        return "server";
    }
    "unknown"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Service;

    #[test]
    fn mac_normalisation() {
        assert_eq!(normalize_mac("0:1a:2b:3:4:5").as_deref(), Some("00:1a:2b:03:04:05"));
        assert_eq!(normalize_mac("(incomplete)"), None);
    }

    #[test]
    fn vendor_lookup() {
        // 00:03:93 is an Apple OUI.
        assert!(vendor_for_mac("00:03:93:00:00:01").unwrap().contains("Apple"));
        assert_eq!(vendor_for_mac("02:00:00:00:00:01").as_deref(), Some("Private (randomized MAC)"));
        assert!(vendor_for_mac("da:a1:19:00:00:00").unwrap().contains("randomized"));
    }

    fn svc(port: u16, name: &str, source: Source) -> Service {
        Service { port, proto: "tcp", name: name.into(), detail: None, source }
    }

    #[test]
    fn classification() {
        let ip = Ipv4Addr::new(192, 168, 1, 50);
        let mut h = Host::new(ip);
        assert_eq!(classify(&h), "unknown");
        h.services.push(svc(9100, "jetdirect", Source::Probe));
        assert_eq!(classify(&h), "printer");

        let mut h = Host::new(ip);
        h.services.push(svc(8009, "_googlecast._tcp", Source::Mdns));
        assert_eq!(classify(&h), "media");

        let mut h = Host::new(ip);
        h.services.push(svc(7000, "_airplay._tcp", Source::Mdns));
        h.services.push(svc(22, "ssh", Source::Probe));
        assert_eq!(classify(&h), "computer");

        let mut h = Host::new(ip);
        h.is_gateway = true;
        assert_eq!(classify(&h), "router");

        let mut h = Host::new(ip);
        h.services.push(svc(8080, "http-alt", Source::Probe));
        assert_eq!(classify(&h), "server");
    }
}
