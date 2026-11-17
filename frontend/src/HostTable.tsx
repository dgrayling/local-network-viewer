import { useMemo, useState } from 'react'
import { DeviceIcon } from './icons'
import type { Palette } from './theme'
import { displayName, prettyService, TYPE_LABELS, type Host } from './types'

type Key = 'name' | 'ip' | 'type' | 'vendor' | 'services' | 'rtt' | 'seen'

const ipNum = (ip: string) => ip.split('.').reduce((a, o) => a * 256 + Number(o), 0)

const sorters: Record<Key, (a: Host, b: Host) => number> = {
  name: (a, b) => displayName(a).localeCompare(displayName(b)),
  ip: (a, b) => ipNum(a.ip) - ipNum(b.ip),
  type: (a, b) => a.device_type.localeCompare(b.device_type),
  vendor: (a, b) => (a.vendor ?? '~').localeCompare(b.vendor ?? '~'),
  services: (a, b) => a.services.length - b.services.length,
  rtt: (a, b) => (a.rtt_ms ?? 1e9) - (b.rtt_ms ?? 1e9),
  seen: (a, b) => a.last_seen.localeCompare(b.last_seen),
}

interface Props {
  hosts: Host[]
  filter: string
  selected: string | null
  palette: Palette
  onSelect: (ip: string) => void
}

export function HostTable({ hosts, filter, selected, palette, onSelect }: Props) {
  const [sort, setSort] = useState<{ key: Key; dir: 1 | -1 }>({ key: 'ip', dir: 1 })
  const rows = useMemo(() => {
    const r = hosts.filter((h) => matches(h, filter))
    r.sort((a, b) => sorters[sort.key](a, b) * sort.dir)
    return r
  }, [hosts, filter, sort])

  const th = (key: Key, label: string, cls?: string) => (
    <th className={cls}>
      <button
        className={sort.key === key ? 'sorted' : undefined}
        onClick={() => setSort((s) => ({ key, dir: s.key === key ? ((-s.dir) as 1 | -1) : 1 }))}
      >
        {label}
        {sort.key === key ? (sort.dir === 1 ? ' ↑' : ' ↓') : ''}
      </button>
    </th>
  )

  return (
    <div className="table-wrap">
      <table>
        <thead>
          <tr>
            {th('name', 'Device')}
            {th('ip', 'IP')}
            {th('type', 'Type', 'hide-sm')}
            {th('vendor', 'Vendor', 'hide-sm')}
            {th('services', 'Services')}
            {th('rtt', 'Latency', 'num hide-sm')}
          </tr>
        </thead>
        <tbody>
          {rows.map((h) => (
            <tr key={h.ip} className={`${h.online ? '' : 'offline'} ${selected === h.ip ? 'sel' : ''}`} onClick={() => onSelect(h.ip)}>
              <td>
                <div className="cell-name">
                  <span className={`dot ${h.online ? 'on' : 'off'}`} />
                  <DeviceIcon type={h.device_type} color={palette.types[h.device_type]} size={16} />
                  <span>{displayName(h)}</span>
                </div>
              </td>
              <td className="mono">{h.ip}</td>
              <td className="hide-sm">{TYPE_LABELS[h.device_type]}</td>
              <td className="hide-sm muted">{h.vendor ?? '—'}</td>
              <td>
                <div className="chips">
                  {[...new Map(h.services.map((s) => [s.port, s])).values()].slice(0, 6).map((s) => (
                    <span key={s.port} className="chip" title={s.detail ?? undefined}>
                      {prettyService(s.name)}
                      <span className="chip-port">{s.port}</span>
                    </span>
                  ))}
                  {new Set(h.services.map((s) => s.port)).size > 6 && <span className="chip more">…</span>}
                </div>
              </td>
              <td className="num hide-sm mono">{h.rtt_ms != null ? `${h.rtt_ms} ms` : '—'}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {rows.length === 0 && <p className="empty pad">No devices match “{filter}”.</p>}
    </div>
  )
}

export function matches(h: Host, q: string): boolean {
  if (!q) return true
  const hay = [
    h.ip,
    h.mac,
    h.vendor,
    h.hostname,
    h.mdns_name,
    h.friendly_name,
    h.model,
    TYPE_LABELS[h.device_type],
    ...h.services.flatMap((s) => [String(s.port), s.name, s.detail]),
  ]
    .filter(Boolean)
    .join(' ')
    .toLowerCase()
  return q
    .toLowerCase()
    .split(/\s+/)
    .every((t) => hay.includes(t))
}
