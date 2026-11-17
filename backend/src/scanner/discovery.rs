//! Host discovery: ICMP sweep + TCP "knock" + ARP table.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures::stream::{self, StreamExt};
use surge_ping::{Client, Config, PingIdentifier, PingSequence};
use tokio::net::TcpStream;

use super::enrich;
use crate::state::Shared;

const SWEEP_INTERVAL: Duration = Duration::from_secs(30);
const PING_TIMEOUT: Duration = Duration::from_millis(1000);
const KNOCK_TIMEOUT: Duration = Duration::from_millis(400);
/// Ports that many ping-blocking devices still answer on (incl. RST = alive).
const KNOCK_PORTS: &[u16] = &[80, 443, 22, 445, 62078, 8080, 7000];
/// Every Nth sweep, knock on every address (not just known hosts).
const FULL_KNOCK_EVERY: u64 = 4;
/// Consecutive missed sweeps before a host is marked offline.
const OFFLINE_AFTER: u32 = 3;

pub async fn run(state: Shared) {
    let client = match Client::new(&Config::default()) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!("ICMP unavailable ({e}); falling back to TCP/ARP discovery only");
            None
        }
    };

    let mut sweep_no: u64 = 0;
    loop {
        sweep(&state, client.as_ref(), sweep_no).await;
        sweep_no += 1;
        tokio::select! {
            _ = tokio::time::sleep(SWEEP_INTERVAL) => {}
            _ = state.rescan.notified() => { sweep_no = 0; }
        }
    }
}

async fn sweep(state: &Shared, client: Option<&Client>, sweep_no: u64) {
    let targets: Vec<Ipv4Addr> = state
        .net
        .subnet
        .hosts()
        .filter(|ip| *ip != state.net.self_ip)
        .collect();
    let total = targets.len() * 2;
    let done = Arc::new(AtomicUsize::new(0));
    state.set_status(|s| { s.phase = "sweeping"; s.progress = 0.0; }).await;

    // Phase 1: ICMP echo to every address.
    let mut alive: HashSet<Ipv4Addr> = HashSet::new();
    let mut rtts = Vec::new();
    if let Some(client) = client {
        let results: Vec<(Ipv4Addr, Option<f64>)> = stream::iter(targets.iter().copied().enumerate())
            .map(|(i, ip)| {
                let done = done.clone();
                let state = state.clone();
                async move {
                    let mut pinger = client.pinger(IpAddr::V4(ip), PingIdentifier((i as u16) ^ 0x5a5a)).await;
                    pinger.timeout(PING_TIMEOUT);
                    let r = pinger.ping(PingSequence(0), &[0u8; 16]).await.ok().map(|(_, d)| d.as_secs_f64() * 1000.0);
                    report_progress(&state, &done, total).await;
                    (ip, r)
                }
            })
            .buffer_unordered(256)
            .collect()
            .await;
        for (ip, rtt) in results {
            if let Some(rtt) = rtt {
                alive.insert(ip);
                rtts.push((ip, rtt));
            }
        }
    }

    // Phase 2: TCP knock. Known hosts every sweep; the whole range periodically.
    let known: HashSet<Ipv4Addr> = state.hosts.read().await.keys().copied().collect();
    let full = sweep_no.is_multiple_of(FULL_KNOCK_EVERY);
    let knock_targets: Vec<Ipv4Addr> = targets
        .iter()
        .copied()
        .filter(|ip| !alive.contains(ip) && (full || known.contains(ip)))
        .collect();
    done.store(total / 2 + (total / 2 - knock_targets.len()), Ordering::Relaxed);
    let knocked: Vec<Ipv4Addr> = stream::iter(knock_targets)
        .map(|ip| {
            let state = state.clone();
            let done = done.clone();
            async move {
                let r = knock(&state, ip).await;
                report_progress(&state, &done, total).await;
                r.then_some(ip)
            }
        })
        .buffer_unordered(96)
        .filter_map(|x| async move { x })
        .collect()
        .await;
    alive.extend(knocked);

    // Phase 3: ARP table for MAC addresses (populated by the traffic above).
    let arp = read_arp(state).await;

    // Apply results.
    for (ip, rtt) in &rtts {
        let rtt = *rtt;
        state.update_host(*ip, |h| { h.touch(); h.rtt_ms = Some((rtt * 10.0).round() / 10.0); }).await;
    }
    for ip in &alive {
        if !rtts.iter().any(|(r, _)| r == ip) {
            state.update_host(*ip, |h| { h.touch(); h.rtt_ms = None; }).await;
        }
    }
    let known: HashSet<Ipv4Addr> = state.hosts.read().await.keys().copied().collect();
    for (ip, mac) in &arp {
        let seen_now = alive.contains(ip);
        let is_new = !known.contains(ip);
        // An ARP entry alone is weak evidence (macOS caches them for ~20 min), so it can
        // introduce a host, but only active replies keep it online.
        if seen_now || is_new || state.hosts.read().await.get(ip).map(|h| h.mac.as_ref() != Some(mac)).unwrap_or(false) {
            let mac = mac.clone();
            state.update_host(*ip, |h| { h.set_mac(mac); }).await;
        }
    }

    // Age out hosts we did not hear from this round.
    let stale: Vec<Ipv4Addr> = state
        .hosts
        .read()
        .await
        .values()
        .filter(|h| !h.is_self && !alive.contains(&h.ip))
        .map(|h| h.ip)
        .collect();
    let recent = Utc::now() - chrono::Duration::seconds(SWEEP_INTERVAL.as_secs() as i64);
    for ip in stale {
        state
            .update_host(ip, |h| {
                // mDNS/SSDP activity within the last interval also counts as alive.
                if h.last_seen > recent {
                    return;
                }
                h.missed += 1;
                if h.missed >= OFFLINE_AFTER {
                    h.online = false;
                    h.rtt_ms = None;
                }
            })
            .await;
    }

    state
        .set_status(|s| {
            s.phase = "idle";
            s.progress = 1.0;
            s.sweeps += 1;
            s.last_sweep = Some(Utc::now());
        })
        .await;

    // Kick off reverse DNS for hosts that do not have it yet.
    let pending: Vec<Ipv4Addr> = state.hosts.read().await.values().filter(|h| !h.rdns_done).map(|h| h.ip).collect();
    for ip in pending {
        tokio::spawn(enrich::reverse_dns(state.clone(), ip));
    }
}

async fn report_progress(state: &Shared, done: &AtomicUsize, total: usize) {
    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_multiple_of(64) {
        let p = (n as f32 / total as f32).min(1.0);
        state.set_status(|s| s.progress = p).await;
    }
}

/// Returns true if the host answered on any knock port (accept *or* refuse).
async fn knock(state: &Shared, ip: Ipv4Addr) -> bool {
    for &port in KNOCK_PORTS {
        let _permit = state.conn_limit.acquire().await.unwrap();
        match tokio::time::timeout(KNOCK_TIMEOUT, TcpStream::connect(SocketAddr::from((ip, port)))).await {
            Ok(Ok(_)) => return true,
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => return true,
            Ok(Err(e)) if matches!(e.raw_os_error(), Some(libc::EHOSTDOWN) | Some(libc::EHOSTUNREACH)) => return false,
            _ => {}
        }
    }
    false
}

async fn read_arp(state: &Shared) -> Vec<(Ipv4Addr, String)> {
    let out = match tokio::process::Command::new("arp").arg("-an").output().await {
        Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
        Err(e) => {
            tracing::warn!("arp failed: {e}");
            return Vec::new();
        }
    };
    parse_arp(&out, &state.net.interface)
        .into_iter()
        .filter(|(ip, _)| state.in_subnet(*ip))
        .collect()
}

/// Parse `arp -an` output (macOS/BSD and Linux net-tools style).
pub fn parse_arp(out: &str, iface: &str) -> Vec<(Ipv4Addr, String)> {
    out.lines()
        .filter_map(|line| {
            let ip_start = line.find('(')? + 1;
            let ip_end = line[ip_start..].find(')')? + ip_start;
            let ip: Ipv4Addr = line[ip_start..ip_end].parse().ok()?;
            let rest = &line[ip_end + 1..];
            let mac_raw = rest.split_whitespace().skip_while(|t| *t != "at").nth(1)?;
            let mac = enrich::normalize_mac(mac_raw)?;
            if let Some(on) = rest.split_whitespace().skip_while(|t| *t != "on").nth(1)
                && on != iface {
                    return None;
                }
            let first = u8::from_str_radix(&mac[..2], 16).ok()?;
            if mac == "ff:ff:ff:ff:ff:ff" || first & 0x01 != 0 {
                return None; // broadcast / multicast
            }
            Some((ip, mac))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_macos_arp() {
        let out = "\
? (192.168.4.1) at 74:ac:b9:1:2:3 on en0 ifscope [ethernet]
? (192.168.4.9) at (incomplete) on en0 ifscope [ethernet]
? (192.168.4.20) at da:a1:19:aa:bb:cc on en0 ifscope [ethernet]
? (192.168.7.255) at ff:ff:ff:ff:ff:ff on en0 ifscope [ethernet]
? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]
? (10.0.0.5) at 11:22:33:44:55:66 on utun2 [ethernet]
";
        let r = parse_arp(out, "en0");
        assert_eq!(
            r,
            vec![
                (Ipv4Addr::new(192, 168, 4, 1), "74:ac:b9:01:02:03".to_string()),
                (Ipv4Addr::new(192, 168, 4, 20), "da:a1:19:aa:bb:cc".to_string()),
            ]
        );
    }
}

