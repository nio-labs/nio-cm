import { describe, it, expect } from 'vitest'
import type { Desk, TerminalPane } from '../types'
import { pickBestAvailablePane, scoreDeskForDispatch } from './queueStore'

function makeDesk(id: string, cpu: number, memUsed: number, memTotal: number): Desk {
  return {
    id,
    name: id,
    url: 'ws://127.0.0.1:1422/ws',
    transport: 'local',
    telemetry: {
      cpu_percent: cpu,
      mem_used_mb: memUsed,
      mem_total_mb: memTotal,
      disk_free_gb: 50,
      disk_total_gb: 100,
    },
  }
}

function makePane(id: string, shell: string, deskId: string): TerminalPane {
  return {
    id,
    sessionId: `sess-${id}`,
    title: shell,
    shell,
    cwd: '~',
    deskId,
    status: 'idle',
    createdAt: 0,
    sequenceId: 1,
  }
}

describe('queueStore resource scheduler', () => {
  it('scores desks with more free CPU/RAM and lower latency higher', () => {
    const busy = makeDesk('busy', 88, 14000, 16000)
    const fast = makeDesk('fast', 12, 4000, 16000)
    expect(scoreDeskForDispatch(fast, 10)).toBeGreaterThan(scoreDeskForDispatch(busy, 80))
  })

  it('picks the highest-resource idle agent pane and skips shells and busy panes', () => {
    const desks: Record<string, Desk> = {
      busy: makeDesk('busy', 90, 14000, 16000),
      fast: makeDesk('fast', 10, 2000, 16000),
    }
    const panes = [
      makePane('p-shell', 'bash', 'fast'),
      makePane('p-running', 'codex', 'fast'),
      makePane('p-busy-idle', 'codex', 'busy'),
      makePane('p-fast-idle', 'claude', 'fast'),
    ]
    const statuses = {
      'p-shell': 'idle' as const,
      'p-running': 'running' as const,
      'p-busy-idle': 'idle' as const,
      'p-fast-idle': 'idle' as const,
    }
    const isAgent = (s: string) => ['codex', 'claude', 'nio'].includes(s)

    const bestAny = pickBestAvailablePane(
      panes,
      statuses,
      isAgent,
      (id) => desks[id || 'fast'],
      () => 10,
      () => true
    )
    expect(bestAny?.pane.id).toBe('p-fast-idle')

    const bestCodex = pickBestAvailablePane(
      panes,
      statuses,
      isAgent,
      (id) => desks[id || 'fast'],
      () => 10,
      () => true,
      'codex'
    )
    expect(bestCodex?.pane.id).toBe('p-busy-idle')
  })
})
