import { describe, it, expect, beforeEach } from 'vitest'
import { useKeybindings } from './useKeybindings'

describe('useKeybindings', () => {
  beforeEach(() => {
    localStorage.clear()
  })

  it('updates and resets editable keybindings', () => {
    const kb = useKeybindings()
    kb.resetAll()
    kb.updateBinding('shortcuts', 'Ctrl+Shift+/')
    const updated = kb.bindings.value.find((b) => b.id === 'shortcuts')
    expect(updated?.combo).toBe('Ctrl+Shift+/')

    kb.resetAll()
    const reset = kb.bindings.value.find((b) => b.id === 'shortcuts')
    expect(reset?.combo).toBe('Ctrl+/')
  })
})
