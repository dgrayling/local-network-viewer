use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::{broadcast, Notify, RwLock, Semaphore};

use crate::net_info::NetInfo;
use crate::scanner::enrich;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Probe,
    Mdns,
    Ssdp,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Service {
    pub port: u16,
    pub proto: &'static str,
    pub name: String,
    pub detail: Option<String>,
    pub source: Source,
}

#[derive(Clone, Debug, Serialize)]
pub struct Host {
    pub ip: Ipv4Addr,
    pub mac: Option<String>,
    pub vendor: Option<String>,
    pub hostname: Option<String>,
    pub mdns_name: Option<String>,
    pub friendly_name: Option<String>,
    pub model: Option<String>,
    pub device_type: &'static str,
    pub services: Vec<Service>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub online: bool,
    pub is_gateway: bool,
    pub is_self: bool,
    pub rtt_ms: Option<f64>,
    pub ports_scanned: bool,
    #[serde(skip)]
    pub missed: u32,
    #[serde(skip)]
    pub last_port_scan: Option<Instant>,
    #[serde(skip)]
    pub rdns_done: bool,
}

impl Host {
    pub fn new(ip: Ipv4Addr) -> Self {
        let now = Utc::now();
        Host {
            ip,
            mac: None,
            vendor: None,
            hostname: None,
            mdns_name: None,
            friendly_name: None,
            model: None,
            device_type: "unknown",
            services: Vec::new(),
            first_seen: now,
            last_seen: now,
            online: true,
            is_gateway: false,
            is_self: false,
            rtt_ms: None,
            ports_scanned: false,
            missed: 0,
            last_port_scan: None,
            rdns_done: false,
        }
    }

    /// Mark the host as seen alive right now.
    pub fn touch(&mut self) {
        self.last_seen = Utc::now();
        self.online = true;
        self.missed = 0;
    }

    /// Insert or replace a service identified by (source, port, name).
    pub fn upsert_service(&mut self, svc: Service) {
        if let Some(existing) = self
            .services
            .iter_mut()
            .find(|s| s.source == svc.source && s.port == svc.port && s.name == svc.name)
        {
            *existing = svc;
        } else {
            self.services.push(svc);
            self.services.sort_by(|a, b| a.port.cmp(&b.port).then(a.source.cmp(&b.source)));
        }
    }

    pub fn set_mac(&mut self, mac: String) {
        if self.mac.as_deref() != Some(mac.as_str()) {
            self.vendor = enrich::vendor_for_mac(&mac);
            self.mac = Some(mac);
        }
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct ScanStatus {
    pub phase: &'static str,
    pub progress: f32,
    pub sweeps: u64,
    pub last_sweep: Option<DateTime<Utc>>,
    pub port_scans_pending: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Host { host: Box<Host> },
    Status { status: ScanStatus },
}

pub struct AppState {
    pub net: NetInfo,
    pub hosts: RwLock<HashMap<Ipv4Addr, Host>>,
    pub status: RwLock<ScanStatus>,
    pub tx: broadcast::Sender<Event>,
    /// Wakes the discovery loop for an immediate sweep.
    pub rescan: Notify,
    /// Bounds the number of concurrent outgoing TCP connections.
    pub conn_limit: Semaphore,
}

pub type Shared = Arc<AppState>;

impl AppState {
    pub fn new(net: NetInfo) -> Shared {
        let (tx, _) = broadcast::channel(1024);
        
        Arc::new(AppState {
            hosts: RwLock::new(HashMap::new()),
            status: RwLock::new(ScanStatus { phase: "starting", ..Default::default() }),
            tx,
            rescan: Notify::new(),
            conn_limit: Semaphore::new(256),
            net,
        })
    }

    /// Apply `f` to the host (creating it if needed), recompute derived
    /// fields, and broadcast the result. Returns whether the host was new.
    pub async fn update_host<F: FnOnce(&mut Host)>(&self, ip: Ipv4Addr, f: F) -> bool {
        let mut hosts = self.hosts.write().await;
        let is_new = !hosts.contains_key(&ip);
        let host = hosts.entry(ip).or_insert_with(|| {
            let mut h = Host::new(ip);
            h.is_gateway = Some(ip) == self.net.gateway;
            h.is_self = ip == self.net.self_ip;
            h
        });
        f(host);
        host.device_type = enrich::classify(host);
        let snapshot = host.clone();
        drop(hosts);
        let _ = self.tx.send(Event::Host { host: Box::new(snapshot) });
        is_new
    }

    pub async fn set_status<F: FnOnce(&mut ScanStatus)>(&self, f: F) {
        let mut st = self.status.write().await;
        f(&mut st);
        let snapshot = st.clone();
        drop(st);
        let _ = self.tx.send(Event::Status { status: snapshot });
    }

    pub async fn snapshot(&self) -> Vec<Host> {
        let mut v: Vec<Host> = self.hosts.read().await.values().cloned().collect();
        v.sort_by_key(|h| h.ip);
        v
    }

    pub fn in_subnet(&self, ip: Ipv4Addr) -> bool {
        self.net.subnet.contains(&ip) && ip != self.net.subnet.network() && ip != self.net.subnet.broadcast()
    }
}
