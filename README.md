# Network Map

A live map of your local network: which devices are online and what services they run.

- **backend/** — Rust (axum + tokio). Sweeps the subnet (ICMP + TCP knock + ARP), probes ~45 common
  TCP ports with banner/HTTP-title grabbing, listens for mDNS/Bonjour and SSDP/UPnP announcements,
  and pushes changes over a WebSocket. No root and no nmap needed.
- **frontend/** — React + Vite + Cytoscape.js. Graph view (router at the center), sortable/filterable
  table, and a details panel per device.

## Download

The [latest release](../../releases/latest) has a build for Apple Silicon Macs. Unpack it and
run `./netviewer` from the folder, then open http://127.0.0.1:8787. The binary isn't notarised:
run `xattr -d com.apple.quarantine netviewer` first if macOS blocks it.

## Run

```sh
cd frontend && npm install && npm run build   # once, or after UI changes
cd ../backend && cargo run --release
```

Open http://127.0.0.1:8787.

For UI development, run the backend and `npm run dev` in `frontend/` (http://localhost:5173; it proxies
`/api` and `/ws` to the backend).

Settings (environment variables): `NETVIEWER_ADDR` (default `127.0.0.1:8787`), `NETVIEWER_STATIC`
(path to the built UI), `RUST_LOG` (e.g. `netviewer=debug`).

## Timing

- Discovery sweep every 30 s. It knocks on every address every 4th sweep and on known hosts every
  sweep. A host is marked offline after 3 missed sweeps.
- Ports on each online host are re-probed every 5 minutes. **Rescan** starts both right away.
- mDNS runs continuously. SSDP searches every 60 s.

## Notes

- **macOS MAC privacy:** recent macOS versions hide MAC addresses and ARP entries from processes
  that aren't Apple-signed, so vendor names may be missing. The UI shows a notice when this happens.
  Everything else works normally.
- On first run, macOS may ask to allow local network access. Allow it, or discovery will find little.
- The server listens on localhost only. Only scan networks you own or are allowed to scan.

## License

Copyright © 2026 Daniel Grayling. All rights reserved. This is proprietary software: see [LICENSE](LICENSE). It is provided as is, without warranty, and the author accepts no liability for its use.

Only scan networks you own or are authorised to scan.
