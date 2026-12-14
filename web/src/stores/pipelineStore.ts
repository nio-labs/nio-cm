import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { useWebSocket } from '../composables/useWebSocket'
import { useQueueStore } from './queueStore'

export type StepType = 'command' | 'agent_prompt'
export type StepCondition = 'always' | 'on_success' | 'on_failure'
export type StepRunStatus = 'pending' | 'running' | 'success' | 'failed' | 'skipped'

export interface PipelineStep {
  id: string
  name: string
  type: StepType
  deskId: string
  cwd: string
  command: string
  agentCommand?: string
  condition: StepCondition
}

export interface Pipeline {
  id: string
  name: string
  description?: string
  builtin?: boolean
  createdAt: number
  steps: PipelineStep[]
}

export interface StepRunResult {
  status: StepRunStatus
  output: string
  exitCode?: number
  durationMs?: number
}

const STORAGE_KEY = 'niocm_pipelines'

const BUILTIN_PIPELINES: Pipeline[] = [
  {
    id: 'builtin-test-autofix',
    name: 'Test → Auto-Fix with Agent',
    description: 'Run tests on a Desk; if any fail, send the error output to an idle AI agent.',
    builtin: true,
    createdAt: 0,
    steps: [
      {
        id: 'step-test',
        name: 'Run Test Suite',
        type: 'command',
        deskId: 'local',
        cwd: '~',
        command: 'pnpm test',
        condition: 'always',
      },
      {
        id: 'step-fix',
        name: 'Auto-Fix Failures',
        type: 'agent_prompt',
        deskId: 'local',
        cwd: '~',
        command: 'Fix the failing tests from this output:\n\n{{prev_output}}',
        agentCommand: 'any',
        condition: 'on_failure',
      },
    ],
  },
  {
    id: 'builtin-pull-build',
    name: 'Git Pull → Build Check',
    description: 'Pull latest changes and run a production build if pull succeeds.',
    builtin: true,
    createdAt: 0,
    steps: [
      {
        id: 'step-pull',
        name: 'Git Pull Rebase',
        type: 'command',
        deskId: 'local',
        cwd: '~',
        command: 'git pull --rebase',
        condition: 'always',
      },
      {
        id: 'step-build',
        name: 'Build Project',
        type: 'command',
        deskId: 'local',
        cwd: '~',
        command: 'pnpm build',
        condition: 'on_success',
      },
    ],
  },
]

export function shouldRunStep(condition: StepCondition, prevSucceeded: boolean): boolean {
  if (condition === 'always') return true
  if (condition === 'on_success') return prevSucceeded
  return !prevSucceeded
}

export function interpolatePipelineText(
  template: string,
  prevOutput: string,
  prevStatus: string
): string {
  return template
    .replaceAll('{{prev_output}}', prevOutput)
    .replaceAll('{{prev_status}}', prevStatus)
}

export const usePipelineStore = defineStore('pipelines', () => {
  const ws = useWebSocket()
  const queueStore = useQueueStore()

  const customPipelines = ref<Pipeline[]>([])
  const activeRunPipelineId = ref<string | null>(null)
  const isRunning = ref(false)
  const abortRequested = ref(false)
  const stepResults = ref<Record<string, StepRunResult>>({})

  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw)
      if (Array.isArray(parsed)) {
        customPipelines.value = parsed.filter(
          (p) => p && typeof p.id === 'string' && typeof p.name === 'string' && Array.isArray(p.steps)
        )
      }
    }
  } catch {
    console.warn('Failed to parse pipelines from localStorage')
  }

  function persist() {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(customPipelines.value))
  }

  const allPipelines = computed<Pipeline[]>(() => [
    ...customPipelines.value,
    ...BUILTIN_PIPELINES,
  ])

  function savePipeline(input: {
    id?: string
    name: string
    description?: string
    steps: PipelineStep[]
  }): Pipeline | null {
    const trimmed = input.name.trim()
    if (!trimmed || input.steps.length === 0) return null

    const existingIdx = input.id
      ? customPipelines.value.findIndex((p) => p.id === input.id)
      : -1
    const pipeline: Pipeline = {
      id:
        existingIdx >= 0
          ? input.id!
          : `pipe_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
      name: trimmed,
      description: input.description?.trim() || undefined,
      builtin: false,
      createdAt: existingIdx >= 0 ? customPipelines.value[existingIdx].createdAt : Date.now(),
      steps: input.steps.map((s) => ({ ...s })),
    }
    if (existingIdx >= 0) {
      customPipelines.value[existingIdx] = pipeline
    } else {
      customPipelines.value.unshift(pipeline)
    }
    persist()
    return pipeline
  }

  function deletePipeline(id: string) {
    const next = customPipelines.value.filter((p) => p.id !== id)
    if (next.length !== customPipelines.value.length) {
      customPipelines.value = next
      persist()
    }
  }

  function stopRun() {
    abortRequested.value = true
  }

  async function runPipeline(pipelineId: string): Promise<{ ok: boolean; error?: string }> {
    const pipeline = allPipelines.value.find((p) => p.id === pipelineId)
    if (!pipeline) return { ok: false, error: 'Pipeline not found' }
    if (isRunning.value) return { ok: false, error: 'A pipeline is already running' }

    activeRunPipelineId.value = pipeline.id
    isRunning.value = true
    abortRequested.value = false

    const initial: Record<string, StepRunResult> = {}
    for (const step of pipeline.steps) {
      initial[step.id] = { status: 'pending', output: '' }
    }
    stepResults.value = initial

    let prevSucceeded = true
    let prevOutput = ''
    let prevStatus = 'pending'

    try {
      for (let i = 0; i < pipeline.steps.length; i++) {
        if (abortRequested.value) break
        const step = pipeline.steps[i]
        if (i > 0 && !shouldRunStep(step.condition, prevSucceeded)) {
          stepResults.value[step.id] = { status: 'skipped', output: 'Condition not met' }
          continue
        }

        stepResults.value[step.id] = { status: 'running', output: '' }
        const resolved = interpolatePipelineText(step.command, prevOutput, prevStatus)

        if (step.type === 'command') {
          try {
            const res = await ws.sendCommand<{
              ok?: boolean
              exit_code?: number
              output?: string
              duration_ms?: number
            }>(
              'run_pipeline_command',
              { command: resolved, cwd: step.cwd || '~', timeoutSecs: 120 },
              step.deskId || 'local'
            )
            const ok = Boolean(res?.ok)
            const out = res?.output ?? ''
            stepResults.value[step.id] = {
              status: ok ? 'success' : 'failed',
              output: out,
              exitCode: res?.exit_code,
              durationMs: res?.duration_ms,
            }
            prevSucceeded = ok
            prevOutput = out
            prevStatus = ok ? 'success' : 'failed'
          } catch (e: unknown) {
            const errMsg = e instanceof Error ? e.message : String(e)
            stepResults.value[step.id] = {
              status: 'failed',
              output: errMsg,
            }
            prevSucceeded = false
            prevOutput = errMsg
            prevStatus = 'failed'
          }
        } else {
          const targetAgent = step.agentCommand || 'any'
          const item = queueStore.enqueue(resolved, targetAgent)
          const outMsg = `Dispatched prompt to Auto-Dispatch Queue (${item?.id || 'queued'}, target: ${targetAgent}).`
          stepResults.value[step.id] = {
            status: 'success',
            output: outMsg,
          }
          prevSucceeded = true
          prevOutput = outMsg
          prevStatus = 'success'
        }
      }
      return { ok: prevSucceeded }
    } finally {
      isRunning.value = false
    }
  }

  return {
    customPipelines,
    allPipelines,
    activeRunPipelineId,
    isRunning,
    stepResults,
    savePipeline,
    deletePipeline,
    runPipeline,
    stopRun,
  }
})
