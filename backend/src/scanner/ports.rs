//! TCP port probing with lightweight banner / HTTP title grabbing.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

use crate::state::{Service, Shared, Source};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const BANNER_TIMEOUT: Duration = Duration::from_millis(1200);
const RESCAN_AFTER: Duration = Duration::from_secs(300);
const MAX_PARALLEL_HOSTS: usize = 8;

pub const PORTS: &[(u16, &str)] = &[
    (21, "ftp"), (22, "ssh"), (23, "telnet"), (25, "smtp"), (53, "dns"), (80, "http"),
    (110, "pop3"), (139, "netbios"), (143, "imap"), (443, "https"), (445, "smb"), (548, "afp"),
    (554, "rtsp"), (631, "ipp"), (993, "imaps"), (1400, "sonos"), (1883, "mqtt"), (2049, "nfs"),
    (3000, "http-dev"), (3306, "mysql"), (3389, "rdp"), (5000, "upnp/http"), (5001, "https-alt"),
    (5432, "postgres"), (5900, "vnc"), (6379, "redis"), (7000, "airplay"), (8000, "http-alt"),
    (8008, "chromecast"), (8009, "cast"), (8080, "http-proxy"), (8081, "http-alt"),
    (8123, "home-assistant"), (8443, "https-alt"), (8888, "http-alt"), (9000, "http-alt"),
    (9090, "web-console"), (9100, "jetdirect"), (10000, "webmin"), (11434, "ollama"),
    (27017, "mongodb"), (32400, "plex"), (49152, "upnp"), (62078, "iphone-sync"),
];

const HTTP_PORTS: &[u16] = &[80, 1400, 3000, 5000, 7000, 8000, 8008, 8080, 8081, 8123, 8888, 9000, 9090, 10000, 11434, 32400, 49152];
const HTTPS_PORTS: &[u16] = &[443, 5001, 8443];
/// Protocols where the server speaks first.
const BANNER_PORTS: &[u16] = &[21, 22, 23, 25, 110, 143, 3306];

pub async fn run(state: Shared) {
    loop {
        let due: Vec<Ipv4Addr> = state
            .hosts
            .read()
            .await
            .values()
            .filter(|h| h.online && h.last_port_scan.is_none_or(|t| t.elapsed() > RESCAN_AFTER))
            .map(|h| h.ip)
            .collect();
        if !due.is_empty() {
            let n = due.len();
            state.set_status(|s| s.port_scans_pending = n).await;
            stream::iter(due)
                .for_each_concurrent(MAX_PARALLEL_HOSTS, |ip| {
                    let state = state.clone();
                    async move {
                        scan_host(&state, ip).await;
                        state.set_status(|s| s.port_scans_pending = s.port_scans_pending.saturating_sub(1)).await;
                    }
                })
                .await;
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

pub async fn scan_host(state: &Shared, ip: Ipv4Addr) {
    let mut tasks = tokio::task::JoinSet::new();
    for &(port, name) in PORTS {
        let state = state.clone();
        tasks.spawn(async move {
            let stream = {
                let _permit = state.conn_limit.acquire().await.ok()?;
                tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(SocketAddr::from((ip, port))))
                    .await
                    .ok()?
                    .ok()?
            };
            let detail = identify(stream, ip, port).await;
            Some(Service { port, proto: "tcp", name: name.to_string(), detail, source: Source::Probe })
        });
    }
    let found: Vec<Service> = tasks.join_all().await.into_iter().flatten().collect();

    state
        .update_host(ip, |h| {
            h.services.retain(|s| s.source != Source::Probe);
            for s in found {
                h.upsert_service(s);
            }
            h.last_port_scan = Some(Instant::now());
            h.ports_scanned = true;
            if !h.services.is_empty() {
                h.touch();
            }
        })
        .await;
}

async fn identify(mut stream: TcpStream, ip: Ipv4Addr, port: u16) -> Option<String> {
    if BANNER_PORTS.contains(&port) {
        let mut buf = [0u8; 256];
        let n = tokio::time::timeout(BANNER_TIMEOUT, stream.read(&mut buf)).await.ok()?.ok()?;
        return clean_line(&buf[..n]);
    }
    drop(stream);
    if HTTP_PORTS.contains(&port) {
        return http_info(&format!("http://{ip}:{port}/")).await;
    }
    if HTTPS_PORTS.contains(&port) {
        return http_info(&format!("https://{ip}:{port}/")).await;
    }
    None
}

pub fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .tls_danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::limited(3))
            .user_agent("netviewer/0.1")
            .build()
            .expect("http client")
    })
}

async fn http_info(url: &str) -> Option<String> {
    let resp = http_client().get(url).send().await.ok()?;
    let server = resp
        .headers()
        .get(reqwest::header::SERVER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let status = resp.status().as_u16();
    let body = read_limited(resp, 64 * 1024).await;
    let title = extract_title(&body);
    let parts: Vec<String> = [title.map(|t| format!("\u{201c}{t}\u{201d}")), server, Some(format!("HTTP {status}"))]
        .into_iter()
        .flatten()
        .collect();
    Some(parts.join(" \u{00b7} "))
}

async fn read_limited(mut resp: reqwest::Response, limit: usize) -> String {
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        buf.extend_from_slice(&chunk);
        if buf.len() >= limit {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

pub fn extract_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let open_end = lower[start..].find('>')? + start + 1;
    let end = lower[open_end..].find("</title")? + open_end;
    let t = html[open_end..end].split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(80).collect())
}

fn clean_line(bytes: &[u8]) -> Option<String> {
    let s: String = String::from_utf8_lossy(bytes)
        .lines()
        .next()?
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
        assert_eq!(extract_title("<html><TITLE>\n  My  Router </TITLE>").as_deref(), Some("My Router"));
        assert_eq!(extract_title("<title></title>"), None);
        assert_eq!(extract_title("no title"), None);
    }

    #[test]
    fn banners() {
        assert_eq!(clean_line(b"SSH-2.0-OpenSSH_9.6\r\n").as_deref(), Some("SSH-2.0-OpenSSH_9.6"));
        assert_eq!(clean_line(b""), None);
    }
}
