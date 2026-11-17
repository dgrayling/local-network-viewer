import { useEffect, useState } from 'react'
import type { DeviceType } from './types'

export interface Palette {
  surface: string
  text: string
  muted: string
  edge: string
  accent: string
  types: Record<DeviceType, string>
}

const light: Palette = {
  surface: '#ffffff',
  text: '#0f172a',
  muted: '#64748b',
  edge: '#cbd5e1',
  accent: '#0284c7',
  types: {
    router: '#0284c7',
    computer: '#4f46e5',
    phone: '#9333ea',
    printer: '#c2410c',
    media: '#db2777',
    nas: '#0f766e',
    iot: '#15803d',
    server: '#b45309',
    unknown: '#64748b',
  },
}

const dark: Palette = {
  surface: '#111827',
  text: '#e5e7eb',
  muted: '#94a3b8',
  edge: '#334155',
  accent: '#38bdf8',
  types: {
    router: '#38bdf8',
    computer: '#818cf8',
    phone: '#c084fc',
    printer: '#fb923c',
    media: '#f472b6',
    nas: '#2dd4bf',
    iot: '#4ade80',
    server: '#fbbf24',
    unknown: '#94a3b8',
  },
}

export function usePalette(): Palette {
  const query = '(prefers-color-scheme: dark)'
  const [isDark, setDark] = useState(() => matchMedia(query).matches)
  useEffect(() => {
    const mq = matchMedia(query)
    const fn = (e: MediaQueryListEvent) => setDark(e.matches)
    mq.addEventListener('change', fn)
    return () => mq.removeEventListener('change', fn)
  }, [])
  return isDark ? dark : light
}
