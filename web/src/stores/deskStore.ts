import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import type { Desk, DeskTelemetry, DeskTransport, TailscalePeerInfo } from '../types'
import { useSessionStore } from './sessionStore'

const STORAGE_KEY = 'niocm_desks'

export function defaultLocalWsUrl(): string {
  const loc = window.location
  if ('__TAURI_INTERNALS__' in window) {
    return 'ws://127.0.0.1:1422/ws'
  }
  if (loc.port === '5174') {
    return `ws://${loc.hostname}:1422/ws`
  }
  const proto = loc.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${proto}//${loc.host}/ws`
}

export function normalizeDeskWsUrl(raw: string): string {
  let url = raw.trim()
  if (url.startsWith('http://')) url = `ws://${url.slice(7)}`
  else if (url.startsWith('https://')) url = `wss://${url.slice(8)}`
  else if (!url.startsWith('ws://') && !url.startsWith('wss://')) {
    url = `ws://${url}`
  }
  try {
    const parsed = new URL(url)
    if (!parsed.pathname || parsed.pathname === '/') {
      parsed.pathname = '/ws'
    }
    return parsed.toString()
  } catch {
    return url
  }
}

export function inferDeskTransport(url: string): DeskTransport {
  const lower = url.toLowerCase()
  if (lower.includes('.ts.net') || lower.includes('100.')) return 'tailscale'
  if (lower.includes('trycloudflare.com') || lower.includes('cfargotunnel')) return 'cloudflared'
  if (lower.includes('.railway.app') || lower.includes('up.railway.app')) return 'railway'
  if (lower.includes('127.0.0.1') || lower.includes('localhost')) return 'local'
  return 'lan'
}

export const useDeskStore = defineStore('desks', () => {
  const sessionStore = useSessionStore()
  const workspaceDesks = ref<Record<string, Desk[]>>({})
  const tailscalePeers = ref<TailscalePeerInfo[]>([])

  try {
    const saved = localStorage.getItem(STORAGE_KEY)
    if (saved) {
      const parsed = JSON.parse(saved)
      if (Array.isArray(parsed)) {
        // Migrate legacy global desk list into the active workspace
        const legacy = parsed.filter((d) => d && d.id && d.id !== 'local' && d.url)
        if (legacy.length) {
          workspaceDesks.value[sessionStore.activeSessionId] = legacy
        }
      } else if (parsed && typeof parsed === 'object') {
        workspaceDesks.value = parsed
      }
    }
  } catch (_) {}

  watch(
    workspaceDesks,
    (map) => {
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(map))
      } catch (_) {}
    },
    { deep: true }
  )

  const localDesk = ref<Desk>({
    id: 'local',
    name: 'Local',
    url: defaultLocalWsUrl(),
    transport: 'local',
    isLocal: true,
  })

  const remoteDesks = computed<Desk[]>(
    () => workspaceDesks.value[sessionStore.activeSessionId] || []
  )

  const desks = computed<Desk[]>(() => [localDesk.value, ...remoteDesks.value])

  function hasRemoteDesk(id: string): boolean {
    return Object.values(workspaceDesks.value).some((list) => list.some((d) => d.id === id))
  }

  function getDesk(id?: string): Desk {
    const target = id || 'local'
    if (target === 'local') return localDesk.value
    const activeMatch = remoteDesks.value.find((d) => d.id === target)
    if (activeMatch) return activeMatch
    for (const list of Object.values(workspaceDesks.value)) {
      const match = list.find((d) => d.id === target)
      if (match) return match
    }
    return localDesk.value
  }

  function deskLabel(id?: string): string {
    return getDesk(id).name
  }

  function deskHttpUrl(id: string | undefined, path: string): string {
    const d = getDesk(id)
    let base = d.url
      .replace(/^ws:\/\//i, 'http://')
      .replace(/^wss:\/\//i, 'https://')
      .replace(/\/ws\/?$/i, '')
    if (base.endsWith('/')) base = base.slice(0, -1)
    const cleanPath = path.startsWith('/') ? path : `/${path}`
    const full = `${base}${cleanPath}`
    if (!d.token) return full
    const sep = full.includes('?') ? '&' : '?'
    return `${full}${sep}token=${encodeURIComponent(d.token)}`
  }

  function addDesk(input: { name: string; alias?: string; url: string; token?: string; transport?: DeskTransport }): Desk {
    const sId = sessionStore.activeSessionId
    const normalizedUrl = normalizeDeskWsUrl(input.url)
    const cleanAlias = input.alias?.trim().replace(/^@+/, '').toLowerCase().replace(/\s+/g, '-') || undefined
    const desk: Desk = {
      id: `desk-${Date.now()}-${Math.floor(Math.random() * 1000)}`,
      name: input.name.trim() || 'Remote Desk',
      alias: cleanAlias,
      url: normalizedUrl,
      token: input.token?.trim() || undefined,
      transport: input.transport || inferDeskTransport(normalizedUrl),
      isLocal: false,
    }
    if (!workspaceDesks.value[sId]) {
      workspaceDesks.value[sId] = []
    }
    workspaceDesks.value[sId].push(desk)
    return desk
  }

  function removeDesk(id: string) {
    if (id === 'local') return
    const sId = sessionStore.activeSessionId
    if (!workspaceDesks.value[sId]) return
    workspaceDesks.value[sId] = workspaceDesks.value[sId].filter((d) => d.id !== id)
  }

  function updateDeskMetadata(
    id: string,
    info: {
      hostname?: string
      machine_type?: string
      os?: string
      arch?: string
      cpu_cores?: number
      version?: string
      auth_required?: boolean
      tailscale_peers?: TailscalePeerInfo[]
      available_agents?: string[]
      telemetry?: DeskTelemetry
    }
  ) {
    if (Array.isArray(info.tailscale_peers)) {
      tailscalePeers.value = info.tailscale_peers
    }
    if (id === 'local') {
      localDesk.value = {
        ...localDesk.value,
        hostname: info.hostname || localDesk.value.hostname,
        machine_type: info.machine_type || localDesk.value.machine_type,
        os: info.os || localDesk.value.os,
        arch: info.arch || localDesk.value.arch,
        cpu_cores: info.cpu_cores ?? localDesk.value.cpu_cores,
        version: info.version || localDesk.value.version,
        auth_required: info.auth_required ?? localDesk.value.auth_required,
        available_agents: Array.isArray(info.available_agents)
          ? info.available_agents
          : localDesk.value.available_agents,
        telemetry: info.telemetry || localDesk.value.telemetry,
      }
      return
    }
    for (const list of Object.values(workspaceDesks.value)) {
      const target = list.find((d) => d.id === id)
      if (target) {
        if (info.hostname) target.hostname = info.hostname
        if (info.machine_type) target.machine_type = info.machine_type
        if (info.os) target.os = info.os
        if (info.arch) target.arch = info.arch
        if (info.cpu_cores !== undefined) target.cpu_cores = info.cpu_cores
        if (info.version) target.version = info.version
        if (info.auth_required !== undefined) target.auth_required = info.auth_required
        if (Array.isArray(info.available_agents)) target.available_agents = info.available_agents
        if (info.telemetry) target.telemetry = info.telemetry
      }
    }
  }

  return {
    desks,
    remoteDesks,
    localDesk,
    tailscalePeers,
    hasRemoteDesk,
    getDesk,
    deskLabel,
    deskHttpUrl,
    addDesk,
    removeDesk,
    updateDeskMetadata,
  }
})
