import { useEffect, useReducer, useRef } from 'react'
import type { Host, NetworkInfo, ScanStatus, ServerMessage } from './types'

export interface NetworkState {
  connected: boolean
  network: NetworkInfo | null
  status: ScanStatus | null
  hosts: Map<string, Host>
  /** IPs that changed recently, for a highlight pulse. */
  changed: Map<string, number>
}

type Action = { kind: 'message'; msg: ServerMessage } | { kind: 'connected'; value: boolean }

const initial: NetworkState = {
  connected: false,
  network: null,
  status: null,
  hosts: new Map(),
  changed: new Map(),
}

function significant(a: Host | undefined, b: Host): boolean {
  if (!a) return true
  return (
    a.online !== b.online ||
    a.services.length !== b.services.length ||
    a.device_type !== b.device_type ||
    displayLike(a) !== displayLike(b)
  )
}
const displayLike = (h: Host) => `${h.friendly_name}|${h.mdns_name}|${h.hostname}|${h.vendor}`

function reducer(state: NetworkState, action: Action): NetworkState {
  if (action.kind === 'connected') return { ...state, connected: action.value }
  const msg = action.msg
  switch (msg.type) {
    case 'snapshot':
      return {
        ...state,
        network: msg.network,
        status: msg.status,
        hosts: new Map(msg.hosts.map((h) => [h.ip, h])),
      }
    case 'host': {
      const hosts = new Map(state.hosts)
      const prev = hosts.get(msg.host.ip)
      hosts.set(msg.host.ip, msg.host)
      let changed = state.changed
      if (significant(prev, msg.host) && state.status && state.status.sweeps > 0) {
        changed = new Map(changed)
        changed.set(msg.host.ip, Date.now())
      }
      return { ...state, hosts, changed }
    }
    case 'status':
      return { ...state, status: msg.status }
  }
}

export function useNetwork(): NetworkState {
  const [state, dispatch] = useReducer(reducer, initial)
  const retry = useRef(0)

  useEffect(() => {
    let ws: WebSocket | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    let closed = false

    const connect = () => {
      const proto = location.protocol === 'https:' ? 'wss' : 'ws'
      ws = new WebSocket(`${proto}://${location.host}/ws`)
      ws.onopen = () => {
        retry.current = 0
        dispatch({ kind: 'connected', value: true })
      }
      ws.onmessage = (e) => dispatch({ kind: 'message', msg: JSON.parse(e.data) })
      ws.onclose = () => {
        dispatch({ kind: 'connected', value: false })
        if (closed) return
        const delay = Math.min(10_000, 500 * 2 ** retry.current++)
        timer = setTimeout(connect, delay)
      }
    }
    connect()
    return () => {
      closed = true
      clearTimeout(timer)
      ws?.close()
    }
  }, [])

  return state
}

export async function triggerRescan() {
  await fetch('/api/scan', { method: 'POST' })
}
