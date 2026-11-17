import cytoscape, { type Core, type ElementDefinition } from 'cytoscape'
import { useEffect, useRef } from 'react'
import { iconDataUri } from './icons'
import type { Palette } from './theme'
import { displayName, type Host } from './types'

interface Props {
  hosts: Host[]
  gateway: string | null
  selected: string | null
  changed: Map<string, number>
  palette: Palette
  onSelect: (ip: string | null) => void
}

function nodeData(h: Host, palette: Palette) {
  const color = palette.types[h.device_type]
  const name = displayName(h)
  return {
    id: h.ip,
    label: name === h.ip ? h.ip : `${truncate(name, 22)}\n${h.ip}`,
    color,
    icon: iconDataUri(h.device_type, color),
    online: h.online ? 1 : 0,
    gateway: h.is_gateway ? 1 : 0,
    self: h.is_self ? 1 : 0,
  }
}

const truncate = (s: string, n: number) => (s.length > n ? `${s.slice(0, n - 1)}…` : s)

function styles(p: Palette): cytoscape.StylesheetJson {
  return [
    {
      selector: 'node',
      style: {
        width: 46,
        height: 46,
        'background-color': p.surface,
        'background-image': 'data(icon)',
        'background-width': '58%',
        'background-height': '58%',
        'border-width': 2,
        'border-color': 'data(color)',
        label: 'data(label)',
        'text-wrap': 'wrap',
        'text-valign': 'bottom',
        'text-margin-y': 7,
        'font-size': 11,
        'font-family': 'Inter, system-ui, sans-serif',
        color: p.text,
        'text-background-color': p.surface,
        'text-background-opacity': 0.85,
        'text-background-padding': '2px',
        'text-background-shape': 'roundrectangle',
        'transition-property': 'border-width, opacity, border-color',
        'transition-duration': 300,
      },
    },
    { selector: 'node[gateway = 1]', style: { width: 64, height: 64, 'border-width': 3, 'font-weight': 600 } },
    { selector: 'node[self = 1]', style: { 'border-style': 'double', 'border-width': 5 } },
    { selector: 'node[online = 0]', style: { opacity: 0.4, 'border-style': 'dashed' } },
    { selector: 'node.pulse', style: { 'border-width': 7 } },
    {
      selector: 'node:selected',
      style: { 'border-width': 5, 'overlay-color': p.accent, 'overlay-opacity': 0.12, 'overlay-padding': 6 },
    },
    {
      selector: 'edge',
      style: {
        width: 1.5,
        'line-color': p.edge,
        'curve-style': 'straight',
        label: 'data(label)',
        'font-size': 9,
        color: p.muted,
        'text-rotation': 'autorotate',
        'text-background-color': p.surface,
        'text-background-opacity': 1,
        'text-background-padding': '1px',
      },
    },
    { selector: 'edge[online = 0]', style: { 'line-style': 'dashed', opacity: 0.5 } },
  ]
}

export function NetworkGraph({ hosts, gateway, selected, changed, palette, onSelect }: Props) {
  const container = useRef<HTMLDivElement>(null)
  const cyRef = useRef<Core | null>(null)
  const onSelectRef = useRef(onSelect)
  onSelectRef.current = onSelect

  // Create the graph once.
  useEffect(() => {
    const cy = cytoscape({
      container: container.current,
      style: styles(palette),
      minZoom: 0.2,
      maxZoom: 3,
      wheelSensitivity: 0.3,
      boxSelectionEnabled: false,
    })
    cy.on('tap', 'node', (e) => onSelectRef.current(e.target.id()))
    cy.on('tap', (e) => {
      if (e.target === cy) onSelectRef.current(null)
    })
    cyRef.current = cy
    return () => cy.destroy()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    cyRef.current?.style(styles(palette))
  }, [palette])

  // Diff hosts into the graph; relayout only when the node set changes.
  useEffect(() => {
    const cy = cyRef.current
    if (!cy) return
    const wanted = new Set(hosts.map((h) => h.ip))
    let structural = false

    cy.batch(() => {
      cy.nodes().forEach((n) => {
        if (!wanted.has(n.id())) {
          n.remove()
          structural = true
        }
      })
      const add: ElementDefinition[] = []
      for (const h of hosts) {
        const data = nodeData(h, palette)
        const node = cy.getElementById(h.ip)
        if (node.nonempty()) node.data(data)
        else {
          add.push({ group: 'nodes', data })
          structural = true
        }
      }
      if (add.length) cy.add(add)

      if (gateway && wanted.has(gateway)) {
        for (const h of hosts) {
          if (h.ip === gateway) continue
          const id = `e-${h.ip}`
          const data = {
            id,
            source: gateway,
            target: h.ip,
            online: h.online ? 1 : 0,
            label: h.rtt_ms != null ? `${Math.round(h.rtt_ms)} ms` : '',
          }
          const edge = cy.getElementById(id)
          if (edge.nonempty()) edge.data(data)
          else cy.add({ group: 'edges', data })
        }
      }
    })

    if (structural) {
      const count = cy.nodes().length
      cy.layout({
        name: 'concentric',
        concentric: (n) => (n.data('gateway') ? 2 : 1),
        levelWidth: () => 1,
        minNodeSpacing: count > 30 ? 30 : 60,
        spacingFactor: 1.1,
        animate: true,
        animationDuration: 500,
        fit: true,
        padding: 60,
        sort: (a, b) => ipNum(a.id()) - ipNum(b.id()),
        stop: () => clampZoom(cy),
      } as cytoscape.LayoutOptions).run()
    }
  }, [hosts, gateway, palette])

  // Briefly pulse nodes that changed.
  useEffect(() => {
    const cy = cyRef.current
    if (!cy) return
    const now = Date.now()
    for (const [ip, t] of changed) {
      if (now - t > 1500) continue
      const n = cy.getElementById(ip)
      n.addClass('pulse')
      setTimeout(() => n.removeClass('pulse'), 700)
    }
  }, [changed])

  useEffect(() => {
    const cy = cyRef.current
    if (!cy) return
    cy.nodes(':selected').unselect()
    if (selected) cy.getElementById(selected).select()
  }, [selected, hosts])

  return (
    <div className="graph-wrap">
      <div ref={container} className="graph" />
      <button
        className="fit-btn"
        onClick={() => {
          const cy = cyRef.current
          if (!cy) return
          cy.fit(cy.elements(), 60)
          clampZoom(cy)
        }}
      >
        Fit
      </button>
    </div>
  )
}

/** Small networks would otherwise be fitted at a huge zoom level. */
function clampZoom(cy: Core) {
  const max = 1.15
  if (cy.zoom() > max) {
    cy.zoom(max)
    cy.center()
  }
}

const ipNum = (ip: string) => ip.split('.').reduce((a, o) => a * 256 + Number(o), 0)
