import { defineStore } from 'pinia'
import { ref, watch } from 'vue'

export interface QuickMacro {
  id: string
  label: string
  command: string
}

const STORAGE_KEY = 'niocm_quick_macros'

const DEFAULT_MACROS: QuickMacro[] = [
  { id: 'macro-git-status', label: 'git status', command: 'git status -sb' },
  { id: 'macro-test', label: 'pnpm test', command: 'pnpm test -- --run' },
  { id: 'macro-cargo-test', label: 'cargo test', command: 'cargo test' },
]

export const useMacroStore = defineStore('macros', () => {
  const macros = ref<QuickMacro[]>([...DEFAULT_MACROS])

  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw)
      if (Array.isArray(parsed)) {
        macros.value = parsed.filter(
          (m) => m && typeof m.id === 'string' && typeof m.label === 'string' && typeof m.command === 'string'
        )
      }
    }
  } catch {
    // ignore invalid localStorage
  }

  watch(
    macros,
    (val) => {
      try {
        localStorage.setItem(STORAGE_KEY, JSON.stringify(val))
      } catch {
        // ignore storage quota
      }
    },
    { deep: true }
  )

  function addMacro(label: string, command: string): QuickMacro | null {
    const l = label.trim()
    const c = command.trim()
    if (!l || !c) return null
    const item: QuickMacro = {
      id: `macro-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      label: l,
      command: c,
    }
    macros.value = [...macros.value.slice(0, 11), item]
    return item
  }

  function removeMacro(id: string) {
    macros.value = macros.value.filter((m) => m.id !== id)
  }

  function resetDefaults() {
    macros.value = [...DEFAULT_MACROS]
  }

  return {
    macros,
    addMacro,
    removeMacro,
    resetDefaults,
  }
})
