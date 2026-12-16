import { describe, it, expect, beforeEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useMacroStore } from './macroStore'

describe('useMacroStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('adds, removes, and resets quick macros', () => {
    const store = useMacroStore()
    const initialCount = store.macros.length
    expect(initialCount).toBeGreaterThan(0)

    const added = store.addMacro('Build', 'pnpm build')
    expect(added).not.toBeNull()
    expect(store.macros.length).toBe(initialCount + 1)

    store.removeMacro(added!.id)
    expect(store.macros.length).toBe(initialCount)

    store.resetDefaults()
    expect(store.macros.length).toBe(3)
  })
})
