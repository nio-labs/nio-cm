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
