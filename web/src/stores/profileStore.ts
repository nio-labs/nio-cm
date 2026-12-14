import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { useGridStore } from './gridStore'
import { useSessionStore } from './sessionStore'
import { useSettingsStore } from './settingsStore'
import { useWebSocket } from '../composables/useWebSocket'

export interface ProfilePaneTemplate {
  title: string
  shell: string
  args?: string[]
  cwd: string
  deskId?: string
}

export interface LayoutProfile {
  id: string
  name: string
  description?: string
  builtin?: boolean
  createdAt: number
  panes: ProfilePaneTemplate[]
  splitRatio?: {
    columns: number[]
    rows: number[]
  }
}

const STORAGE_KEY = 'niocm_layout_profiles'

const BUILTIN_PROFILES: LayoutProfile[] = [
  {
    id: 'builtin-agent-pair',
    name: 'Agent Pair (NioAI + Shell)',
    description: '2-pane split with NioAI on the left and a local shell on the right',
    builtin: true,
    createdAt: 0,
    panes: [
      { title: 'NioAI', shell: 'nio', cwd: '~', deskId: 'local' },
      { title: 'Shell', shell: 'bash', cwd: '~', deskId: 'local' },
    ],
  },
  {
    id: 'builtin-tri-agent',
    name: 'Tri-Agent Swarm',
    description: '3 parallel panes: NioAI + Claude + Codex',
    builtin: true,
    createdAt: 0,
    panes: [
      { title: 'NioAI', shell: 'nio', cwd: '~', deskId: 'local' },
      { title: 'Claude', shell: 'claude', cwd: '~', deskId: 'local' },
      { title: 'Codex', shell: 'codex', cwd: '~', deskId: 'local' },
    ],
  },
  {
    id: 'builtin-dual-shell',
    name: 'Dev + Logs (2x Shell)',
    description: '2-pane shell workspace for running servers and watching logs',
    builtin: true,
    createdAt: 0,
    panes: [
      { title: 'Dev Server', shell: 'bash', cwd: '~', deskId: 'local' },
      { title: 'Logs / Git', shell: 'bash', cwd: '~', deskId: 'local' },
    ],
  },
]

export const useProfileStore = defineStore('profiles', () => {
  const gridStore = useGridStore()
  const sessionStore = useSessionStore()
  const settingsStore = useSettingsStore()
  const ws = useWebSocket()

  const customProfiles = ref<LayoutProfile[]>([])

  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw)
      if (Array.isArray(parsed)) {
        customProfiles.value = parsed.filter(
          (p) => p && typeof p.id === 'string' && typeof p.name === 'string' && Array.isArray(p.panes)
        )
      }
    }
  } catch {
    console.warn('Failed to parse saved layout profiles')
  }

  function persist() {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(customProfiles.value))
  }

  const allProfiles = computed<LayoutProfile[]>(() => [
    ...customProfiles.value,
    ...BUILTIN_PROFILES,
  ])

  function saveCurrentLayout(name: string, description?: string): LayoutProfile | null {
    const trimmed = name.trim()
    if (!trimmed || gridStore.activePanes.length === 0) return null

    const profile: LayoutProfile = {
      id: `profile-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      name: trimmed,
      description: description?.trim() || undefined,
      builtin: false,
      createdAt: Date.now(),
      panes: gridStore.activePanes.map((p) => ({
        title: p.title,
        shell: p.shell,
        args: p.args ? [...p.args] : undefined,
        cwd: p.cwd || '~',
        deskId: p.deskId || 'local',
      })),
      splitRatio: {
        columns: [...gridStore.activeSplitRatio.columns],
        rows: [...gridStore.activeSplitRatio.rows],
      },
    }
    customProfiles.value.unshift(profile)
    persist()
    return profile
  }

  function deleteProfile(id: string) {
    const next = customProfiles.value.filter((p) => p.id !== id)
    if (next.length !== customProfiles.value.length) {
      customProfiles.value = next
      persist()
    }
  }

  async function applyProfile(
    profileId: string,
    mode: 'replace' | 'new_workspace' = 'replace'
  ): Promise<{ ok: boolean; error?: string }> {
    const profile = allProfiles.value.find((p) => p.id === profileId)
    if (!profile) return { ok: false, error: 'Profile not found' }

    const defaultShell = settingsStore.defaultShellByOs.linux || 'bash'
    const resolvedPanes = profile.panes.map((p) => ({
      ...p,
      shell: p.shell === 'bash' ? defaultShell : p.shell,
    }))

    if (mode === 'new_workspace') {
      const createdId = sessionStore.createSession(profile.name)
      if (!createdId) {
        return { ok: false, error: 'Maximum workspace limit reached' }
      }
      gridStore.replaceActiveLayout(resolvedPanes, profile.splitRatio)
      return { ok: true }
    }

    // Kill active PTYs in the replaced workspace before replacing panes
    const oldPanes = [...gridStore.activePanes]
    for (const old of oldPanes) {
      if (old.sessionId) {
        ws.sendCommand('pty_kill', { sessionId: old.sessionId }, old.deskId || 'local').catch(
          () => {}
        )
      }
    }
    gridStore.replaceActiveLayout(resolvedPanes, profile.splitRatio)
    return { ok: true }
  }

  return {
    customProfiles,
    allProfiles,
    saveCurrentLayout,
    deleteProfile,
    applyProfile,
  }
})
