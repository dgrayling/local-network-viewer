export type DeviceType =
  | 'router'
  | 'computer'
  | 'phone'
  | 'printer'
  | 'media'
  | 'nas'
  | 'iot'
  | 'server'
  | 'unknown'

export interface Service {
  port: number
  proto: 'tcp' | 'udp'
  name: string
  detail: string | null
  source: 'probe' | 'mdns' | 'ssdp'
}

export interface Host {
  ip: string
  mac: string | null
  vendor: string | null
  hostname: string | null
  mdns_name: string | null
  friendly_name: string | null
  model: string | null
  device_type: DeviceType
  services: Service[]
  first_seen: string
  last_seen: string
  online: boolean
  is_gateway: boolean
  is_self: boolean
  rtt_ms: number | null
  ports_scanned: boolean
}

export interface NetworkInfo {
  interface: string
  self_ip: string
  self_mac: string | null
  subnet: string
  gateway: string | null
  gateway_mac: string | null
  mac_hidden: boolean
}

export interface ScanStatus {
  phase: 'starting' | 'sweeping' | 'idle'
  progress: number
  sweeps: number
  last_sweep: string | null
  port_scans_pending: number
}

export type ServerMessage =
  | { type: 'snapshot'; network: NetworkInfo; status: ScanStatus; hosts: Host[] }
  | { type: 'host'; host: Host }
  | { type: 'status'; status: ScanStatus }

export const TYPE_LABELS: Record<DeviceType, string> = {
  router: 'Router',
  computer: 'Computer',
  phone: 'Phone / tablet',
  printer: 'Printer',
  media: 'Media / TV',
  nas: 'Storage',
  iot: 'Smart home',
  server: 'Server',
  unknown: 'Unknown',
}

export function displayName(h: Host): string {
  const mdns = h.mdns_name?.replace(/\.local$/, '')
  return h.friendly_name || mdns || h.hostname?.replace(/\.(local|lan|home)$/, '') || h.vendor || h.ip
}

/** Collapse mDNS / probe / SSDP entries on the same port into one row. */
export function groupServices(services: Service[]) {
  const byPort = new Map<number, Service[]>()
  for (const s of services) {
    const list = byPort.get(s.port) ?? []
    list.push(s)
    byPort.set(s.port, list)
  }
  return [...byPort.entries()]
    .sort(([a], [b]) => a - b)
    .map(([port, list]) => ({ port, list }))
}

export function prettyService(name: string): string {
  return name.replace(/^_/, '').replace(/\._(tcp|udp)$/, '')
}
