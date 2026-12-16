import { defineStore } from 'pinia'
import { ref } from 'vue'
import { useDeskStore } from './deskStore'

export interface AppStreamConfig {
  enabled: boolean
  allow_launch: boolean
  allow_input: boolean
  max_fps: number
  jpeg_quality: number
  ghost_display?: boolean
  allowed_apps: string[]
}

export interface InstalledAppEntry {
  id: string
  name: string
  exec_path: string
  os: string
}

export interface OpenWindowEntry {
  window_id: string
  title: string
  process: string
  pid: number
}

export const useAppsStore = defineStore('apps', () => {
  const deskStore = useDeskStore()
  const config = ref<AppStreamConfig>({
    enabled: false,
    allow_launch: false,
    allow_input: true,
    max_fps: 15,
    jpeg_quality: 75,
    ghost_display: false,
    allowed_apps: [],
  })
  const installedApps = ref<InstalledAppEntry[]>([])
  const openWindows = ref<OpenWindowEntry[]>([])
  const allowInput = ref(true)
  const loading = ref(false)
  const error = ref('')

  async function loadConfig(deskId = 'local') {
    try {
      const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/apps/config'))
      const data = await res.json()
      if (data?.ok && data.config) {
        config.value = data.config
      }
    } catch {}
  }

  async function saveConfig(next: AppStreamConfig, deskId = 'local'): Promise<boolean> {
    error.value = ''
    try {
      const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/apps/config'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(next),
      })
      const data = await res.json()
      if (data?.ok && data.config) {
        config.value = data.config
        return true
      }
      error.value = data?.error || `HTTP ${res.status}`
    } catch (e: any) {
      error.value = e?.message || 'Failed to save app stream config'
    }
    return false
  }

  async function fetchInstalledApps(deskId: string, q = '') {
    loading.value = true
    error.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl(deskId, `/api/apps/installed?q=${encodeURIComponent(q)}`)
      )
      const data = await res.json()
      if (!res.ok || !data?.ok) {
        installedApps.value = []
        error.value = data?.error || `HTTP ${res.status}`
        return
      }
      installedApps.value = Array.isArray(data.apps) ? data.apps : []
    } catch (e: any) {
      error.value = e?.message || 'Failed to query installed apps'
    } finally {
      loading.value = false
    }
  }

  async function fetchOpenWindows(deskId: string) {
    loading.value = true
    error.value = ''
    try {
      const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/apps/windows'))
      const data = await res.json()
      if (!res.ok || !data?.ok) {
        openWindows.value = []
        error.value = data?.error || `HTTP ${res.status}`
        return
      }
      openWindows.value = Array.isArray(data.windows) ? data.windows : []
      allowInput.value = data.allow_input !== false
    } catch (e: any) {
      error.value = e?.message || 'Failed to list open windows'
    } finally {
      loading.value = false
    }
  }

  async function launchApp(deskId: string, appId: string) {
    error.value = ''
    const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/apps/launch'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ app_id: appId }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      return null
    }
    await fetchOpenWindows(deskId)
    return data
  }

  async function controlWindow(
    deskId: string,
    windowId: string,
    action: 'focus' | 'resize' | 'minimize' | 'close',
    width?: number,
    height?: number
  ) {
    error.value = ''
    const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/apps/control'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ window_id: windowId, action, width, height }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      return false
    }
    if (action === 'close') {
      await fetchOpenWindows(deskId)
    }
    return true
  }

  return {
    config,
    installedApps,
    openWindows,
    allowInput,
    loading,
    error,
    loadConfig,
    saveConfig,
    fetchInstalledApps,
    fetchOpenWindows,
    launchApp,
    controlWindow,
  }
})
