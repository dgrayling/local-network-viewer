pub mod discovery;
pub mod enrich;
pub mod mdns;
pub mod ports;
pub mod ssdp;

use crate::state::Shared;

/// Seed this machine and the gateway, then start all background scanners.
pub async fn start(state: Shared) {
    let net = state.net.clone();
    state
        .update_host(net.self_ip, |h| {
            if let Some(mac) = net.self_mac.clone() {
                h.set_mac(mac);
            }
            h.hostname = std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|s| !s.is_empty());
            h.rdns_done = true;
        })
        .await;
    if let Some(gw) = net.gateway {
        state
            .update_host(gw, |h| {
                if let Some(mac) = net.gateway_mac.clone() {
                    h.set_mac(mac);
                }
            })
            .await;
    }

    tokio::spawn(discovery::run(state.clone()));
    tokio::spawn(ports::run(state.clone()));
    tokio::spawn(mdns::run(state.clone()));
    tokio::spawn(ssdp::run(state));
}
