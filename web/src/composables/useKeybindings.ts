import { ref } from 'vue'

export interface KeybindingEntry {
  id: string
  category: 'Modals & Search' | 'Navigation & Panes' | 'Workspace & Tools'
  label: string
  combo: string
  defaultCombo: string
  editable?: boolean
}

const STORAGE_KEY = 'niocm_keybindings'

export const DEFAULT_KEYBINDINGS: KeybindingEntry[] = [
  { id: 'cmd_palette', category: 'Modals & Search', label: 'Command Palette', combo: 'Ctrl+K', defaultCombo: 'Ctrl+K', editable: true },
  { id: 'quick_files', category: 'Modals & Search', label: 'Quick File Finder', combo: 'Ctrl+P', defaultCombo: 'Ctrl+P', editable: true },
  { id: 'quick_history', category: 'Modals & Search', label: 'Cross-Desk History Search', combo: 'Ctrl+H', defaultCombo: 'Ctrl+H', editable: true },
  { id: 'global_search', category: 'Modals & Search', label: 'Global Code Search', combo: 'Ctrl+Shift+F', defaultCombo: 'Ctrl+Shift+F', editable: true },
  { id: 'shortcuts', category: 'Modals & Search', label: 'Keyboard Shortcuts', combo: 'Ctrl+/', defaultCombo: 'Ctrl+/', editable: true },
  { id: 'voice_bar', category: 'Workspace & Tools', label: 'Push-to-Talk Prompt Bar', combo: 'Ctrl+Space', defaultCombo: 'Ctrl+Space' },
  { id: 'close_pane', category: 'Navigation & Panes', label: 'Close Active Pane', combo: 'Alt+W', defaultCombo: 'Alt+W' },
  { id: 'zoom_pane', category: 'Navigation & Panes', label: 'Zoom / Restore Pane', combo: 'Alt+Z', defaultCombo: 'Alt+Z' },
  { id: 'jump_pane', category: 'Navigation & Panes', label: 'Jump to Pane #1–#10', combo: 'Alt+1..0', defaultCombo: 'Alt+1..0' },
  { id: 'spatial_focus', category: 'Navigation & Panes', label: 'Focus Spatial Neighbor', combo: 'Alt+Shift+Arrows', defaultCombo: 'Alt+Shift+Arrows' },
  { id: 'spatial_swap', category: 'Navigation & Panes', label: 'Swap Pane Position', combo: 'Alt+Arrows', defaultCombo: 'Alt+Arrows' },
]

function loadOverrides(): Record<string, string> {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    return raw ? (JSON.parse(raw) as Record<string, string>) : {}
  } catch {
    return {}
  }
}

const bindings = ref<KeybindingEntry[]>(
  DEFAULT_KEYBINDINGS.map((b) => ({
    ...b,
    combo: loadOverrides()[b.id] || b.defaultCombo,
  }))
)

export function formatKeyEventCombo(e: KeyboardEvent): string {
  const parts: string[] = []
  if (e.ctrlKey || e.metaKey) parts.push('Ctrl')
  if (e.altKey) parts.push('Alt')
  if (e.shiftKey) parts.push('Shift')
  const key = e.key.length === 1 ? e.key.toUpperCase() : e.key
  if (!['Control', 'Meta', 'Alt', 'Shift'].includes(e.key)) {
    parts.push(key)
  }
  return parts.join('+')
}

export function useKeybindings() {
  function saveOverrides() {
    const map: Record<string, string> = {}
    for (const b of bindings.value) {
      if (b.combo !== b.defaultCombo) {
        map[b.id] = b.combo
      }
    }
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(map))
    } catch {
      // ignore storage quota errors
    }
  }

  function updateBinding(id: string, combo: string) {
    const item = bindings.value.find((b) => b.id === id)
    if (item && item.editable && combo) {
      item.combo = combo
      saveOverrides()
    }
  }

  function resetAll() {
    bindings.value = DEFAULT_KEYBINDINGS.map((b) => ({ ...b }))
    try {
      localStorage.removeItem(STORAGE_KEY)
    } catch {
      // ignore
    }
  }

  function matches(id: string, e: KeyboardEvent): boolean {
    const item = bindings.value.find((b) => b.id === id)
    if (!item) return false
    return formatKeyEventCombo(e).toLowerCase() === item.combo.toLowerCase()
  }

  return {
    bindings,
    updateBinding,
    resetAll,
    matches,
  }
}
