use std::net::Ipv4Addr;

use netdev::ipnet::Ipv4Net;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct NetInfo {
    pub interface: String,
    pub self_ip: Ipv4Addr,
    pub self_mac: Option<String>,
    #[serde(serialize_with = "ser_net")]
    pub subnet: Ipv4Net,
    pub gateway: Option<Ipv4Addr>,
    pub gateway_mac: Option<String>,
    /// macOS hides hardware addresses from non-Apple-signed processes
    /// (they read as 02:00:00:00:00:00 and ARP entries are omitted).
    pub mac_hidden: bool,
}

const PRIVACY_MAC: &str = "02:00:00:00:00:00";

fn real_mac(m: String) -> Option<String> {
    (m != PRIVACY_MAC && m != "00:00:00:00:00:00").then_some(m)
}

fn ser_net<S: serde::Serializer>(n: &Ipv4Net, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&n.trunc().to_string())
}

/// Largest subnet we are willing to sweep (a /20 = 4094 hosts).
const MIN_PREFIX: u8 = 20;

pub fn detect() -> Result<NetInfo, String> {
    let iface = netdev::get_default_interface()?;
    let v4 = iface
        .ipv4
        .first()
        .copied()
        .ok_or_else(|| format!("interface {} has no IPv4 address", iface.name))?;

    let mut subnet = v4.trunc();
    if subnet.prefix_len() < MIN_PREFIX {
        tracing::warn!(
            "subnet {} is very large; limiting sweep to the /{} around this host",
            subnet,
            MIN_PREFIX
        );
        subnet = Ipv4Net::new(v4.addr(), MIN_PREFIX).unwrap().trunc();
    }

    let (gateway, gateway_mac) = match &iface.gateway {
        Some(gw) => (
            gw.ipv4.first().copied(),
            real_mac(gw.mac_addr.to_string()),
        ),
        None => (None, None),
    };

    let raw_self_mac = iface.mac_addr.map(|m| m.to_string());
    let mac_hidden = raw_self_mac.as_deref() == Some(PRIVACY_MAC);
    if mac_hidden {
        tracing::warn!("macOS is hiding MAC addresses from this process; vendor lookup will be limited");
    }
    Ok(NetInfo {
        interface: iface.name.clone(),
        self_ip: v4.addr(),
        self_mac: raw_self_mac.and_then(real_mac),
        subnet,
        gateway,
        gateway_mac,
        mac_hidden,
    })
}
