import { afterEach, describe, expect, it, vi } from 'vitest'
import { mergeTranscript, useVoicePrompt } from './useVoicePrompt'

describe('mergeTranscript', () => {
  it('joins transcript segments cleanly without duplicate spaces', () => {
    expect(mergeTranscript('', 'hello')).toBe('hello')
    expect(mergeTranscript('hello ', ' world')).toBe('hello world')
    expect(mergeTranscript('hello', '')).toBe('hello')
  })
})

describe('useVoicePrompt', () => {
  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).SpeechRecognition
    delete (window as unknown as Record<string, unknown>).webkitSpeechRecognition
  })

  it('falls back gracefully when SpeechRecognition is unavailable', () => {
    const voice = useVoicePrompt()
    expect(voice.supported.value).toBe(false)
    expect(voice.start()).toBe(false)
    expect(voice.error.value).toContain('not supported')
  })

  it('captures final and interim speech results and resets cleanly', () => {
    class MockSpeechRecognition {
      continuous = false
      interimResults = false
      lang = 'en-US'
      onresult: ((ev: unknown) => void) | null = null
      onerror: ((ev: unknown) => void) | null = null
      onend: (() => void) | null = null
      start = vi.fn()
      stop = vi.fn(() => {
        this.onend?.()
      })
      constructor() {
        instance = this
      }
    }

    let instance: MockSpeechRecognition | null = null

    ;(window as unknown as Record<string, unknown>).SpeechRecognition = MockSpeechRecognition

    const voice = useVoicePrompt()
    expect(voice.supported.value).toBe(true)
    expect(voice.start()).toBe(true)
    expect(voice.listening.value).toBe(true)

    ;(instance as MockSpeechRecognition | null)?.onresult?.({
      resultIndex: 0,
      results: [
        { isFinal: true, 0: { transcript: 'add health check' } },
        { isFinal: false, 0: { transcript: 'endpoint' } },
      ],
    })

    expect(voice.transcript.value).toBe('add health check')
    expect(voice.interimTranscript.value).toBe('endpoint')

    voice.stop()
    expect(voice.listening.value).toBe(false)
    voice.reset()
    expect(voice.transcript.value).toBe('')
  })
})
