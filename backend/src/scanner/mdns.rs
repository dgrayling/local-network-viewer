//! Continuous mDNS / DNS-SD (Bonjour) browsing.

use std::collections::HashSet;
use std::net::IpAddr;

use mdns_sd::{ServiceDaemon, ServiceEvent};

use crate::state::{Service, Shared, Source};

const META_QUERY: &str = "_services._dns-sd._udp.local.";

/// Types we browse even if nothing answers the meta-query.
const SEED_TYPES: &[&str] = &[
    "_http._tcp.local.", "_https._tcp.local.", "_ssh._tcp.local.", "_sftp-ssh._tcp.local.", "_smb._tcp.local.",
    "_afpovertcp._tcp.local.", "_ipp._tcp.local.", "_ipps._tcp.local.", "_printer._tcp.local.",
    "_pdl-datastream._tcp.local.", "_airplay._tcp.local.", "_raop._tcp.local.", "_googlecast._tcp.local.",
    "_spotify-connect._tcp.local.", "_hap._tcp.local.", "_matter._tcp.local.", "_companion-link._tcp.local.",
    "_device-info._tcp.local.", "_workstation._tcp.local.", "_sonos._tcp.local.", "_homekit._tcp.local.",
    "_rfb._tcp.local.", "_adisk._tcp.local.", "_home-assistant._tcp.local.", "_mqtt._tcp.local.",
];

pub async fn run(state: Shared) {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("mDNS unavailable: {e}");
            return;
        }
    };
    let mut browsing: HashSet<String> = HashSet::new();
    let (type_tx, mut type_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    // Meta-query: discovers which service types exist on the network.
    if let Ok(rx) = daemon.browse(META_QUERY) {
        let type_tx = type_tx.clone();
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv_async().await {
                if let ServiceEvent::ServiceFound(_, fullname) = ev {
                    // For the meta-query, "fullname" is the service type, e.g. "_http._tcp.local."
                    let _ = type_tx.send(fullname);
                }
            }
        });
    }
    for t in SEED_TYPES {
        let _ = type_tx.send(t.to_string());
    }

    while let Some(ty) = type_rx.recv().await {
        let ty = if ty.ends_with('.') { ty } else { format!("{ty}.") };
        if !ty.ends_with("._tcp.local.") && !ty.ends_with("._udp.local.") {
            continue;
        }
        if !browsing.insert(ty.clone()) {
            continue;
        }
        let rx = match daemon.browse(&ty) {
            Ok(rx) => rx,
            Err(e) => {
                tracing::debug!("browse {ty} failed: {e}");
                continue;
            }
        };
        let state = state.clone();
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv_async().await {
                if let ServiceEvent::ServiceResolved(info) = ev {
                    handle_resolved(&state, &info).await;
                }
            }
        });
    }
}

async fn handle_resolved(state: &Shared, info: &mdns_sd::ResolvedService) {
    let short_type = info.ty_domain.trim_end_matches(".local.").to_string();
    let instance = info
        .fullname
        .strip_suffix(&info.ty_domain)
        .unwrap_or(&info.fullname)
        .trim_end_matches('.')
        .replace("\\032", " ")
        .to_string();
    let host_name = info.host.trim_end_matches('.').to_string();
    let props = &info.txt_properties;
    let model = ["md", "model", "am", "ty", "usb_MDL"]
        .iter()
        .find_map(|k| props.get_property_val_str(k))
        .filter(|s| s.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .map(str::to_string);
    let friendly = props
        .get_property_val_str("fn")
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    for addr in &info.addresses {
        let IpAddr::V4(ip) = addr.to_ip_addr() else { continue };
        if !state.in_subnet(ip) {
            continue;
        }
        let svc = Service {
            port: info.port,
            proto: if short_type.ends_with("._udp") { "udp" } else { "tcp" },
            name: short_type.clone(),
            detail: Some(instance.clone()),
            source: Source::Mdns,
        };
        let host_name = host_name.clone();
        let model = model.clone();
        let friendly = friendly.clone().or_else(|| Some(instance.clone()));
        state
            .update_host(ip, move |h| {
                h.touch();
                h.mdns_name = Some(host_name);
                if model.is_some() {
                    h.model = model;
                }
                if h.friendly_name.is_none() {
                    h.friendly_name = friendly;
                }
                h.upsert_service(svc);
            })
            .await;
    }
}
