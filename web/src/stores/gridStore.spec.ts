import { describe, it, expect, beforeEach } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { MAX_PANES, useGridStore } from './gridStore'

describe('useGridStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('adds panes up to MAX_PANES and scales gridColumns', () => {
    const grid = useGridStore()
    expect(grid.activePanes.length).toBe(0)
    expect(grid.gridColumns).toBe(1)

    const first = grid.addPane('bash', undefined, 'Shell 1')
    expect(first).not.toBeNull()
    expect(first?.sequenceId).toBe(1)
    expect(grid.focusedPaneId).toBe(first?.id)
    expect(grid.gridColumns).toBe(1)

    grid.addPane('bash', undefined, 'Shell 2')
    expect(grid.gridColumns).toBe(2)

    for (let i = 3; i <= MAX_PANES; i++) {
      expect(grid.addPane('bash')).not.toBeNull()
    }
    expect(grid.activePanes.length).toBe(MAX_PANES)
    expect(grid.gridColumns).toBe(4)

    // Exceeding MAX_PANES returns null
    expect(grid.addPane('bash')).toBeNull()
    expect(grid.activePanes.length).toBe(MAX_PANES)
  })

  it('closes a pane and keeps focusedPaneId valid', () => {
    const grid = useGridStore()
    const p1 = grid.addPane('bash')!
    const p2 = grid.addPane('bash')!
    expect(grid.focusedPaneId).toBe(p2.id)

    grid.closePane(p2.id)
    expect(grid.activePanes.map((p) => p.id)).toEqual([p1.id])
    expect(grid.focusedPaneId).toBe(p1.id)
  })

  it('prevents closing locked panes and applies quick layout presets', () => {
    const grid = useGridStore()
    const p1 = grid.addPane('bash')!
    grid.toggleLockPane(p1.id)
    expect(p1.locked).toBe(true)

    grid.closePane(p1.id)
    expect(grid.activePanes.length).toBe(1)

    grid.applyQuickPreset('2x2')
    expect(grid.activePanes.length).toBe(4)
    expect(grid.activeSplitRatio.columns).toEqual([50, 50])

    grid.toggleLockPane(p1.id)
    grid.applyQuickPreset('1+1')
    expect(grid.activePanes.length).toBe(2)
  })
})
