import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import {
  buildAgentCliArgs,
  buildPromptWithHandoff,
  normalizeRemoteCwd,
  stripAnsi,
  useAssembleStore,
} from './assembleStore'
import { useGridStore } from './gridStore'

const sendCommandMock = vi.fn().mockResolvedValue({})

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: sendCommandMock,
  }),
}))

describe('buildAgentCliArgs', () => {
  it('formats model and extra CLI flags cleanly', () => {
    expect(buildAgentCliArgs('', '')).toBeUndefined()
    expect(buildAgentCliArgs('claude-3-7-sonnet', '--dangerously-skip-permissions')).toEqual([
      '--model',
      'claude-3-7-sonnet',
      '--dangerously-skip-permissions',
    ])
  })
})

describe('stripAnsi & buildPromptWithHandoff', () => {
  it('strips ANSI sequences and includes completed prior stage outputs', () => {
    expect(stripAnsi('\x1b[32mDone\x1b[0m\r\n')).toBe('Done\n')

    const run = {
      id: 'asm_handoff',
      goal: 'Ship feature',
      cwd: '/tmp/app',
      status: 'running',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'planning' as const,
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'completed',
          prompt: 'Plan it',
          handoff_id: '',
          output: 'Architecture: add /healthz route.',
        },
        {
          config: {
            role: 'developing' as const,
            enabled: true,
            agent: 'codex',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Implement it',
          handoff_id: '',
          output: '',
        },
      ],
    }

    const prompt = buildPromptWithHandoff(run, run.stages[1])
    expect(prompt).toContain('Implement it')
    expect(prompt).toContain('[Previous Stage Context]')
    expect(prompt).toContain('[planning output]:\nArchitecture: add /healthz route.')
  })
})

describe('useAssembleStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    sendCommandMock.mockClear()
  })

  it('launches a run, spawns first stage pane, and advances to next stage on completion', async () => {
    const store = useAssembleStore()
    const gridStore = useGridStore()

    const initialRun = {
      id: 'asm_123',
      goal: 'Add tests',
      cwd: '/tmp/app',
      status: 'running',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'planning',
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Plan tests',
          handoff_id: '',
          output: '',
        },
        {
          config: {
            role: 'developing',
            enabled: true,
            agent: 'codex',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Write tests',
          handoff_id: '',
          output: '',
        },
      ],
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({
        json: async () => ({ ok: true, run: initialRun }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [{ ...initialRun.stages[0], status: 'running' }, initialRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [{ ...initialRun.stages[0], status: 'completed' }, initialRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...initialRun,
            stages: [
              { ...initialRun.stages[0], status: 'completed' },
              { ...initialRun.stages[1], status: 'running' },
            ],
          },
        }),
      })

    vi.stubGlobal('fetch', fetchMock)

    await store.launchRun({
      goal: 'Add tests',
      cwd: '/tmp/app',
      stages: initialRun.stages.map((s) => s.config as any),
    })

    expect(store.activeRun?.id).toBe('asm_123')
    expect(store.activeStageRole).toBe('planning')
    expect(gridStore.activePanes).toHaveLength(1)
    expect(gridStore.activePanes[0].shell).toBe('claude')

    await store.completeActiveStageAndAdvance()
    expect(store.activeStageRole).toBe('developing')
    expect(gridStore.activePanes).toHaveLength(2)
    expect(gridStore.activePanes[1].shell).toBe('codex')

    vi.unstubAllGlobals()
  })

  it('uses worktree_path cwd across all stages and passes stage env to spawned panes', async () => {
    const store = useAssembleStore()
    const gridStore = useGridStore()

    const worktreeRun = {
      id: 'asm_wt',
      goal: 'Add GPU support',
      cwd: '/tmp/app',
      worktree_branch: 'assemble-1',
      worktree_path: '/tmp/app-wt',
      status: 'running',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'developing',
            enabled: true,
            agent: 'nio',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: true,
            use_gpu_hub: true,
          },
          status: 'pending',
          prompt: 'Implement GPU support',
          env: { OLLAMA_HOST: 'http://10.0.0.5:11434' },
          handoff_id: '',
          output: '',
        },
        {
          config: {
            role: 'verifying',
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Verify GPU support',
          env: {},
          handoff_id: '',
          output: '',
        },
      ],
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ json: async () => ({ ok: true, run: worktreeRun }) })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...worktreeRun,
            stages: [{ ...worktreeRun.stages[0], status: 'running' }, worktreeRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...worktreeRun,
            stages: [{ ...worktreeRun.stages[0], status: 'completed' }, worktreeRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...worktreeRun,
            stages: [
              { ...worktreeRun.stages[0], status: 'completed' },
              { ...worktreeRun.stages[1], status: 'running' },
            ],
          },
        }),
      })

    vi.stubGlobal('fetch', fetchMock)

    await store.launchRun({
      goal: 'Add GPU support',
      cwd: '/tmp/app',
      stages: worktreeRun.stages.map((s) => s.config as any),
    })

    expect(gridStore.activePanes[0].cwd).toBe('/tmp/app-wt')
    expect(gridStore.activePanes[0].env).toEqual({ OLLAMA_HOST: 'http://10.0.0.5:11434' })

    await store.completeActiveStageAndAdvance()
    expect(gridStore.activePanes[1].cwd).toBe('/tmp/app-wt')
    expect(gridStore.activePanes[1].env).toBeUndefined()

    vi.unstubAllGlobals()
  })

  it('syncs worktree patch across desks when next stage targets a different desk', async () => {
    const store = useAssembleStore()
    const gridStore = useGridStore()

    const multiDeskRun = {
      id: 'asm_xdesk',
      goal: 'Cross-desk verify',
      cwd: '/tmp/app',
      worktree_branch: 'assemble-99',
      worktree_path: '/tmp/app-wt',
      status: 'running',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'developing',
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: true,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Develop on local',
          handoff_id: '',
          output: '',
        },
        {
          config: {
            role: 'verifying',
            enabled: true,
            agent: 'nio',
            desk_id: 'gpu-box',
            model: '',
            extra_flags: '',
            use_worktree: false,
            use_gpu_hub: false,
          },
          status: 'pending',
          prompt: 'Verify on gpu-box',
          handoff_id: '',
          output: '',
        },
      ],
    }

    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce({ json: async () => ({ ok: true, run: multiDeskRun }) })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...multiDeskRun,
            stages: [{ ...multiDeskRun.stages[0], status: 'running' }, multiDeskRun.stages[1]],
          },
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...multiDeskRun,
            stages: [{ ...multiDeskRun.stages[0], status: 'completed' }, multiDeskRun.stages[1]],
          },
        }),
      })
      // patch-export from local
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          has_changes: true,
          patch: 'diff --git a/a.txt b/a.txt\n',
          untracked: [],
        }),
      })
      // patch-apply on gpu-box
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          target_cwd: '/tmp/app-wt-assemble-99',
        }),
      })
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...multiDeskRun,
            stages: [
              { ...multiDeskRun.stages[0], status: 'completed' },
              { ...multiDeskRun.stages[1], status: 'running' },
            ],
          },
        }),
      })

    vi.stubGlobal('fetch', fetchMock)

    await store.launchRun({
      goal: 'Cross-desk verify',
      cwd: '/tmp/app',
      stages: multiDeskRun.stages.map((s) => s.config as any),
    })

    await store.completeActiveStageAndAdvance()

    const calledUrls = fetchMock.mock.calls.map((c) => String(c[0]))
    expect(calledUrls.some((u) => u.includes('/api/git/patch-export'))).toBe(true)
    expect(calledUrls.some((u) => u.includes('/api/git/patch-apply'))).toBe(true)
    expect(gridStore.activePanes[1].deskId).toBe('gpu-box')
    expect(gridStore.activePanes[1].cwd).toBe('/tmp/app-wt-assemble-99')

    vi.unstubAllGlobals()
  })

  it('normalizes remote home paths and supports retryStage and cleanupRunWorktree', async () => {
    expect(normalizeRemoteCwd('/home/mn/nio-labs/nio-cm', 'local')).toBe('/home/mn/nio-labs/nio-cm')
    expect(normalizeRemoteCwd('/home/mn/nio-labs/nio-cm', 'gpu-box')).toBe('~/nio-labs/nio-cm')
    expect(normalizeRemoteCwd('/Users/alice/work/app', 'mac-mini')).toBe('~/work/app')

    const store = useAssembleStore()
    const failedRun = {
      id: 'asm_retry',
      goal: 'Retry test',
      cwd: '/tmp/app',
      worktree_branch: 'assemble-2',
      worktree_path: '/tmp/app-wt',
      status: 'failed',
      created_at_ms: 1,
      stages: [
        {
          config: {
            role: 'verifying' as const,
            enabled: true,
            agent: 'claude',
            desk_id: 'local',
            model: '',
            extra_flags: '',
            use_worktree: true,
            use_gpu_hub: false,
          },
          status: 'failed',
          prompt: 'Verify',
          handoff_id: '',
          output: '',
        },
      ],
    }
    store.activeRun = { ...failedRun }

    const fetchMock = vi
      .fn()
      // retryStage -> updateStageRemote(pending)
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...failedRun,
            status: 'running',
            stages: [{ ...failedRun.stages[0], status: 'pending' }],
          },
        }),
      })
      // startNextPendingStage -> updateStageRemote(running)
      .mockResolvedValueOnce({
        json: async () => ({
          ok: true,
          run: {
            ...failedRun,
            status: 'running',
            stages: [{ ...failedRun.stages[0], status: 'running' }],
          },
        }),
      })
      // cleanupRunWorktree -> DELETE /api/worktrees
      .mockResolvedValueOnce({ json: async () => ({ ok: true }) })

    vi.stubGlobal('fetch', fetchMock)

    await store.retryStage('verifying')
    expect(store.activeStageRole).toBe('verifying')

    await store.cleanupRunWorktree(store.activeRun!)
    expect(store.activeRun?.worktree_path).toBe('')
    expect(store.activeRun?.worktree_branch).toBe('')

    vi.unstubAllGlobals()
  })
})
