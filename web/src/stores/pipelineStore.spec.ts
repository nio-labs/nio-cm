import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import {
  interpolatePipelineText,
  shouldRunStep,
  usePipelineStore,
} from './pipelineStore'
import { useQueueStore } from './queueStore'

const sendCommandMock = vi.fn()

vi.mock('../composables/useWebSocket', () => ({
  useWebSocket: () => ({
    sendCommand: sendCommandMock,
  }),
}))

describe('pipeline helpers', () => {
  it('evaluates step conditions and interpolates template variables', () => {
    expect(shouldRunStep('always', false)).toBe(true)
    expect(shouldRunStep('on_success', true)).toBe(true)
    expect(shouldRunStep('on_success', false)).toBe(false)
    expect(shouldRunStep('on_failure', false)).toBe(true)
    expect(shouldRunStep('on_failure', true)).toBe(false)

    expect(
      interpolatePipelineText('Status={{prev_status}} Out={{prev_output}}', 'boom', 'failed')
    ).toBe('Status=failed Out=boom')
  })
})

describe('usePipelineStore', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
    sendCommandMock.mockReset()
  })

  it('runs a command step and triggers an on_failure agent step when command fails', async () => {
    const pipelineStore = usePipelineStore()
    const queueStore = useQueueStore()

    sendCommandMock.mockResolvedValueOnce({
      ok: false,
      exit_code: 1,
      output: 'AssertionError: expected 2 to be 3',
      duration_ms: 42,
    })

    await pipelineStore.runPipeline('builtin-test-autofix')

    expect(pipelineStore.stepResults['step-test']?.status).toBe('failed')
    expect(pipelineStore.stepResults['step-fix']?.status).toBe('success')
    expect(queueStore.items).toHaveLength(1)
    expect(queueStore.items[0].text).toContain('AssertionError: expected 2 to be 3')
  })

  it('skips on_failure agent step when command succeeds', async () => {
    const pipelineStore = usePipelineStore()
    const queueStore = useQueueStore()

    sendCommandMock.mockResolvedValueOnce({
      ok: true,
      exit_code: 0,
      output: 'All tests passed',
      duration_ms: 15,
    })

    await pipelineStore.runPipeline('builtin-test-autofix')

    expect(pipelineStore.stepResults['step-test']?.status).toBe('success')
    expect(pipelineStore.stepResults['step-fix']?.status).toBe('skipped')
    expect(queueStore.items).toHaveLength(0)
  })
})
