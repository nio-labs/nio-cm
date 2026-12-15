import { computed, ref } from 'vue'

interface SpeechRecognitionAlternativeLike {
  transcript: string
}

interface SpeechRecognitionResultLike {
  isFinal: boolean
  0: SpeechRecognitionAlternativeLike
}

interface SpeechRecognitionEventLike {
  resultIndex: number
  results: ArrayLike<SpeechRecognitionResultLike>
}

interface SpeechRecognitionInstance {
  continuous: boolean
  interimResults: boolean
  lang: string
  onresult: ((ev: SpeechRecognitionEventLike) => void) | null
  onerror: ((ev: { error?: string }) => void) | null
  onend: (() => void) | null
  start: () => void
  stop: () => void
}

type SpeechRecognitionCtor = new () => SpeechRecognitionInstance

export function mergeTranscript(base: string, addition: string): string {
  const a = base.trimEnd()
  const b = addition.trim()
  if (!a) return b
  if (!b) return a
  return `${a} ${b}`
}

export function getSpeechRecognitionCtor(): SpeechRecognitionCtor | null {
  if (typeof window === 'undefined') return null
  const w = window as unknown as {
    SpeechRecognition?: SpeechRecognitionCtor
    webkitSpeechRecognition?: SpeechRecognitionCtor
  }
  return w.SpeechRecognition || w.webkitSpeechRecognition || null
}

export function useVoicePrompt() {
  const ctor = getSpeechRecognitionCtor()
  const supported = computed(() => ctor !== null)
  const listening = ref(false)
  const transcript = ref('')
  const interimTranscript = ref('')
  const error = ref('')
  const language = ref('en-US')

  let recognition: SpeechRecognitionInstance | null = null

  function ensureInstance(): SpeechRecognitionInstance | null {
    if (recognition) return recognition
    const Ctor = getSpeechRecognitionCtor()
    if (!Ctor) return null
    const inst = new Ctor()
    inst.continuous = true
    inst.interimResults = true
    inst.lang = language.value
    inst.onresult = (ev) => {
      let interim = ''
      for (let i = ev.resultIndex; i < ev.results.length; i++) {
        const res = ev.results[i]
        const text = res?.[0]?.transcript || ''
        if (res.isFinal) {
          transcript.value = mergeTranscript(transcript.value, text)
        } else {
          interim = mergeTranscript(interim, text)
        }
      }
      interimTranscript.value = interim
    }
    inst.onerror = (ev) => {
      error.value = ev?.error ? `Microphone error: ${ev.error}` : 'Microphone error'
      listening.value = false
    }
    inst.onend = () => {
      listening.value = false
      interimTranscript.value = ''
    }
    recognition = inst
    return inst
  }

  function start() {
    error.value = ''
    const inst = ensureInstance()
    if (!inst) {
      error.value = 'Web Speech API is not supported in this browser; type your prompt below.'
      return false
    }
    try {
      inst.lang = language.value
      inst.start()
      listening.value = true
      return true
    } catch (e: unknown) {
      error.value = e instanceof Error ? e.message : String(e)
      listening.value = false
      return false
    }
  }

  function stop() {
    if (recognition && listening.value) {
      try {
        recognition.stop()
      } catch {}
    }
    listening.value = false
    interimTranscript.value = ''
  }

  function toggle() {
    if (listening.value) stop()
    else start()
  }

  function reset() {
    transcript.value = ''
    interimTranscript.value = ''
    error.value = ''
  }

  return {
    supported,
    listening,
    transcript,
    interimTranscript,
    error,
    language,
    start,
    stop,
    toggle,
    reset,
  }
}
