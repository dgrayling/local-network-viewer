import { useMemo, useState } from 'react'
import { HostPanel } from './HostPanel'
import { HostTable, matches } from './HostTable'
import { DeviceIcon } from './icons'
import { NetworkGraph } from './NetworkGraph'
import { usePalette } from './theme'
import { TYPE_LABELS, type DeviceType } from './types'
import { triggerRescan, useNetwork } from './useNetwork'

type View = 'map' | 'table'

function readView(): View {
  try {
    return localStorage.getItem('netviewer.view') === 'table' ? 'table' : 'map'
  } catch {
    return 'map'
  }
}

export default function App() {
  const net = useNetwork()
  const palette = usePalette()
  const [view, setViewState] = useState<View>(readView)
  const [selected, setSelected] = useState<string | null>(null)
  const [filter, setFilter] = useState('')
  const [showOffline, setShowOffline] = useState(true)
  const [rescanning, setRescanning] = useState(false)

  const setView = (v: View) => {
    setViewState(v)
    try {
      localStorage.setItem('netviewer.view', v)
    } catch {
      /* storage unavailable */
    }
  }

  const all = useMemo(() => [...net.hosts.values()], [net.hosts])
  const visible = useMemo(
    () => all.filter((h) => (showOffline || h.online || h.is_gateway) && matches(h, filter)),
    [all, showOffline, filter],
  )
  const online = all.filter((h) => h.online).length
  const services = all.reduce((n, h) => n + new Set(h.services.map((s) => s.port)).size, 0)
  const types = useMemo(() => [...new Set(all.map((h) => h.device_type))].sort() as DeviceType[], [all])
  const selectedHost = selected ? net.hosts.get(selected) : undefined
  const status = net.status
  const sweeping = status?.phase === 'sweeping' || status?.phase === 'starting'

  const rescan = async () => {
    setRescanning(true)
    try {
      await triggerRescan()
    } finally {
      setTimeout(() => setRescanning(false), 1500)
    }
  }

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <img src="/favicon.svg" alt="" width={26} height={26} />
          <div>
            <h1>Network Map</h1>
            <div className="sub mono">
              {net.network ? `${net.network.subnet} · ${net.network.interface}` : 'connecting…'}
            </div>
          </div>
        </div>

        <div className="stats">
          <Stat label="Online" value={online} />
          <Stat label="Known" value={all.length} />
          <Stat label="Open services" value={services} />
        </div>

        <div className="actions">
          <input
            className="search"
            type="search"
            placeholder="Filter: name, IP, port, service…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          <div className="seg" role="tablist">
            <button className={view === 'map' ? 'active' : ''} onClick={() => setView('map')}>
              Map
            </button>
            <button className={view === 'table' ? 'active' : ''} onClick={() => setView('table')}>
              Table
            </button>
          </div>
          <button className="btn" onClick={rescan} disabled={rescanning || sweeping}>
            {sweeping ? 'Scanning…' : 'Rescan'}
          </button>
        </div>
      </header>

      <div className="progress" aria-hidden={!sweeping}>
        <div
          className="bar"
          style={{ width: sweeping ? `${Math.max(3, (status?.progress ?? 0) * 100)}%` : '0%', opacity: sweeping ? 1 : 0 }}
        />
      </div>

      <div className="statusline">
        <span className={`dot ${net.connected ? 'on' : 'off'}`} />
        {net.connected ? 'Live' : 'Disconnected — retrying'}
        {status?.last_sweep && <> · last sweep {new Date(status.last_sweep).toLocaleTimeString()}</>}
        {status && status.port_scans_pending > 0 && <> · probing ports on {status.port_scans_pending} host(s)</>}
        <label className="toggle">
          <input type="checkbox" checked={showOffline} onChange={(e) => setShowOffline(e.target.checked)} />
          Show offline
        </label>
      </div>

      {net.network?.mac_hidden && (
        <div className="notice">
          macOS is hiding MAC addresses from this app, so hardware vendors can't be shown. Devices, services and
          names are still discovered normally.
        </div>
      )}

      <main className={`content ${selectedHost ? 'with-panel' : ''}`}>
        <section className="stage">
          {view === 'map' ? (
            <>
              <NetworkGraph
                hosts={visible}
                gateway={net.network?.gateway ?? null}
                selected={selected}
                changed={net.changed}
                palette={palette}
                onSelect={setSelected}
              />
              {types.length > 0 && (
                <ul className="legend">
                  {types.map((t) => (
                    <li key={t}>
                      <DeviceIcon type={t} color={palette.types[t]} size={14} />
                      {TYPE_LABELS[t]}
                    </li>
                  ))}
                </ul>
              )}
              {all.length <= 1 && (
                <div className="overlay-msg">{net.connected ? 'Sweeping the network…' : 'Waiting for the backend…'}</div>
              )}
            </>
          ) : (
            <HostTable hosts={visible} filter={filter} selected={selected} palette={palette} onSelect={setSelected} />
          )}
        </section>
        {selectedHost && <HostPanel host={selectedHost} palette={palette} onClose={() => setSelected(null)} />}
      </main>
    </div>
  )
}

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="stat">
      <span className="stat-value">{value}</span>
      <span className="stat-label">{label}</span>
    </div>
  )
}
