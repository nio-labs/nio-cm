export interface ShellIntegrationEvent {
  type: 'prompt_start' | 'command_input' | 'command_start' | 'command_end' | 'cwd'
  exitCode?: number
  cwd?: string
}

const OSC_PATTERN = /\x1b\](133|7);([^\x07\x1b]*)(?:\x07|\x1b\\)/g

function decodeOsc7Url(raw: string): string | null {
  const trimmed = raw.trim()
  if (!trimmed.startsWith('file://')) return null
  try {
    const parsed = new URL(trimmed)
    let path = decodeURIComponent(parsed.pathname)
    // Windows file:///C:/... -> C:/...
    if (/^\/[A-Za-z]:\//.test(path)) {
      path = path.slice(1)
    }
    return path || null
  } catch {
    return null
  }
}

export function parseShellSequences(chunk: string): ShellIntegrationEvent[] {
  if (!chunk || !chunk.includes('\x1b]')) return []
  const events: ShellIntegrationEvent[] = []
  OSC_PATTERN.lastIndex = 0

  let match: RegExpExecArray | null
  while ((match = OSC_PATTERN.exec(chunk)) !== null) {
    const code = match[1]
    const body = match[2] || ''

    if (code === '7') {
      const cwd = decodeOsc7Url(body)
      if (cwd) {
        events.push({ type: 'cwd', cwd })
      }
      continue
    }

    if (code === '133') {
      const [kind, arg] = body.split(';')
      if (kind === 'A') {
        events.push({ type: 'prompt_start' })
      } else if (kind === 'B') {
        events.push({ type: 'command_input' })
      } else if (kind === 'C') {
        events.push({ type: 'command_start' })
      } else if (kind === 'D') {
        const parsed = arg !== undefined && arg !== '' ? Number.parseInt(arg, 10) : undefined
        events.push({
          type: 'command_end',
          exitCode: Number.isFinite(parsed) ? parsed : undefined,
        })
      }
    }
  }

  return events
}

export interface QuickReplyOption {
  label: string
  seq: string
  variant?: 'primary' | 'danger' | 'default'
}

export function detectQuickReplies(tailText: string): QuickReplyOption[] {
  const hasOne = /(?:^|\n)\s*1[.)\]]\s+\S/m.test(tailText)
  const hasTwo = /(?:^|\n)\s*2[.)\]]\s+\S/m.test(tailText)
  const hasThree = /(?:^|\n)\s*3[.)\]]\s+\S/m.test(tailText)

  if (hasOne && hasTwo) {
    const opts: QuickReplyOption[] = [
      { label: '1', seq: '1', variant: 'primary' },
      { label: '2', seq: '2' },
    ]
    if (hasThree) {
      opts.push({ label: '3', seq: '3' })
    }
    opts.push(
      { label: '↑', seq: '\x1b[A' },
      { label: '↓', seq: '\x1b[B' },
      { label: 'Enter', seq: '\r' },
      { label: 'Esc', seq: '\x1b' },
      { label: 'Abort ^C', seq: '\x03', variant: 'danger' }
    )
    return opts
  }

  return [
    { label: 'Yes (y)', seq: 'y\r', variant: 'primary' },
    { label: 'No (n)', seq: 'n\r' },
    { label: 'Enter', seq: '\r' },
    { label: 'Abort ^C', seq: '\x03', variant: 'danger' },
  ]
}
