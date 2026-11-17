import { DeviceIcon } from './icons'
import type { Palette } from './theme'
import { displayName, groupServices, prettyService, TYPE_LABELS, type Host } from './types'

const HTTP_PORTS = new Set([80, 1400, 3000, 5000, 7000, 8000, 8008, 8080, 8081, 8123, 8888, 9000, 9090, 10000, 11434, 32400])
const HTTPS_PORTS = new Set([443, 5001, 8443])

function serviceUrl(ip: string, port: number, names: string[]): string | null {
  if (HTTPS_PORTS.has(port) || names.some((n) => n.startsWith('_https'))) return `https://${ip}:${port}/`
  if (HTTP_PORTS.has(port) || names.some((n) => n.startsWith('_http'))) return `http://${ip}${port === 80 ? '' : `:${port}`}/`
  return null
}

function ago(iso: string): string {
  const s = Math.max(0, Math.round((Date.now() - new Date(iso).getTime()) / 1000))
  if (s < 60) return `${s}s ago`
  if (s < 3600) return `${Math.round(s / 60)} min ago`
  if (s < 86400) return `${Math.round(s / 3600)} h ago`
  return new Date(iso).toLocaleString()
}

export function HostPanel({ host, palette, onClose }: { host: Host; palette: Palette; onClose: () => void }) {
  const color = palette.types[host.device_type]
  const services = groupServices(host.services)
  const rows: [string, string | null][] = [
    ['IP address', host.ip],
    ['MAC address', host.mac],
    ['Vendor', host.vendor],
    ['Model', host.model],
    ['DNS name', host.hostname],
    ['mDNS name', host.mdns_name],
    ['Latency', host.rtt_ms != null ? `${host.rtt_ms} ms` : null],
    ['First seen', ago(host.first_seen)],
    ['Last seen', ago(host.last_seen)],
  ]

  return (
    <aside className="panel">
      <header className="panel-head">
        <span className="panel-icon" style={{ borderColor: color }}>
          <DeviceIcon type={host.device_type} color={color} size={22} />
        </span>
        <div className="panel-title">
          <h2 title={displayName(host)}>{displayName(host)}</h2>
          <div className="panel-sub">
            <span className={`dot ${host.online ? 'on' : 'off'}`} />
            {host.online ? 'Online' : 'Offline'} · {TYPE_LABELS[host.device_type]}
            {host.is_gateway && ' · Gateway'}
            {host.is_self && ' · This computer'}
          </div>
        </div>
        <button className="icon-btn" onClick={onClose} aria-label="Close details">
          ×
        </button>
      </header>

      <dl className="facts">
        {rows
          .filter(([, v]) => v)
          .map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd className={k.includes('address') ? 'mono' : undefined}>{v}</dd>
            </div>
          ))}
      </dl>

      <h3>
        Services <span className="count">{services.length}</span>
      </h3>
      {services.length === 0 ? (
        <p className="empty">
          {host.ports_scanned ? 'No open common ports or advertised services found.' : 'Scanning ports…'}
        </p>
      ) : (
        <ul className="services">
          {services.map(({ port, list }) => {
            const names = list.map((s) => s.name)
            const url = serviceUrl(host.ip, port, names)
            const labels = [...new Set(list.map((s) => prettyService(s.name)))]
            const details = [...new Set(list.map((s) => s.detail).filter(Boolean))]
            return (
              <li key={port}>
                <span className="port mono">{port}</span>
                <div className="svc-body">
                  <div className="svc-name">
                    {url ? (
                      <a href={url} target="_blank" rel="noreferrer">
                        {labels.join(' · ')} ↗
                      </a>
                    ) : (
                      labels.join(' · ')
                    )}
                    {[...new Set(list.map((s) => s.source))].map((src) => (
                      <span key={src} className={`tag tag-${src}`}>
                        {src === 'probe' ? 'port' : src}
                      </span>
                    ))}
                  </div>
                  {details.map((d) => (
                    <div key={d} className="svc-detail">
                      {d}
                    </div>
                  ))}
                </div>
              </li>
            )
          })}
        </ul>
      )}
    </aside>
  )
}
