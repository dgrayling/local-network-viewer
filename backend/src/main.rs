mod net_info;
mod scanner;
mod state;

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::{ServeDir, ServeFile};

use state::{AppState, Shared};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "netviewer=info".into()),
        )
        .init();
    raise_fd_limit();

    let net = net_info::detect().unwrap_or_else(|e| {
        eprintln!("could not detect the local network: {e}");
        std::process::exit(1);
    });
    tracing::info!(
        "interface {} ip {} subnet {} gateway {:?}",
        net.interface,
        net.self_ip,
        net.subnet,
        net.gateway
    );

    let state = AppState::new(net);
    scanner::start(state.clone()).await;

    // NETVIEWER_STATIC, else a `dist` folder beside the binary (release downloads),
    // else the frontend build in the source tree.
    let dist = std::env::var("NETVIEWER_STATIC").map(PathBuf::from).unwrap_or_else(|_| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("dist")))
            .filter(|dir| dir.join("index.html").is_file())
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../frontend/dist")))
    });
    let static_files = ServeDir::new(&dist).fallback(ServeFile::new(dist.join("index.html")));

    let app = Router::new()
        .route("/api/network", get(network))
        .route("/api/hosts", get(hosts))
        .route("/api/scan", post(rescan))
        .route("/ws", get(ws_upgrade))
        .fallback_service(static_files)
        .with_state(state);

    let addr: SocketAddr = std::env::var("NETVIEWER_ADDR")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| ([127, 0, 0, 1], 8787).into());
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap_or_else(|e| {
        eprintln!("cannot bind {addr}: {e}");
        std::process::exit(1);
    });
    tracing::info!("listening on http://{addr}");
    axum::serve(listener, app).await.unwrap();
}

async fn network(State(state): State<Shared>) -> Json<serde_json::Value> {
    let status = state.status.read().await.clone();
    Json(json!({ "network": state.net, "status": status }))
}

async fn hosts(State(state): State<Shared>) -> Json<serde_json::Value> {
    Json(json!(state.snapshot().await))
}

async fn rescan(State(state): State<Shared>) -> Json<serde_json::Value> {
    for h in state.hosts.write().await.values_mut() {
        h.last_port_scan = None;
    }
    state.rescan.notify_one();
    Json(json!({ "ok": true }))
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(state): State<Shared>) -> Response {
    ws.on_upgrade(move |socket| ws_session(socket, state)).into_response()
}

async fn ws_session(mut socket: WebSocket, state: Shared) {
    // Subscribe before taking the snapshot so no event falls in between.
    let mut rx = state.tx.subscribe();
    let snapshot = json!({
        "type": "snapshot",
        "network": state.net,
        "status": state.status.read().await.clone(),
        "hosts": state.snapshot().await,
    });
    if socket.send(Message::Text(snapshot.to_string().into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ev) => {
                    let text = serde_json::to_string(&ev).unwrap();
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    // Client fell behind: resend a full snapshot.
                    let snapshot = json!({
                        "type": "snapshot",
                        "network": state.net,
                        "status": state.status.read().await.clone(),
                        "hosts": state.snapshot().await,
                    });
                    if socket.send(Message::Text(snapshot.to_string().into())).await.is_err() {
                        return;
                    }
                }
                Err(RecvError::Closed) => return,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            },
        }
    }
}

/// Port probing opens many sockets at once; lift the soft fd limit if it is low.
fn raise_fd_limit() {
    unsafe {
        let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 && lim.rlim_cur < 4096 {
            lim.rlim_cur = lim.rlim_max.min(4096);
            libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }
}
