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

export interface DetectedSecret {
  key: string
  value: string
  maskedPreview: string
}

function maskPreview(val: string): string {
  if (val.length <= 8) return '••••'
  return `${val.slice(0, 4)}…${val.slice(-4)}`
}

export function detectSecretAssignment(text: string): DetectedSecret | null {
  if (!text || text.includes('[REDACTED]')) return null

  const assignMatch = text.match(
    /(?:^|[\s;])(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*(?:SECRET|TOKEN|PASSWORD|API_KEY|_KEY))=([^\s'"]+|'[^']+'|"[^"]+")/i
  )
  if (assignMatch) {
    const key = assignMatch[1].toUpperCase()
    const rawVal = assignMatch[2].replace(/^['"]|['"]$/g, '').trim()
    if (rawVal.length >= 8 && !rawVal.startsWith('$') && rawVal !== '[REDACTED]') {
      return { key, value: rawVal, maskedPreview: maskPreview(rawVal) }
    }
  }

  const tokenMatch = text.match(
    /\b((?:sk-ant-|sk-proj-|sk-|ghp_|gho_|ghu_|glpat-|AIza|xoxb-|xoxp-)[A-Za-z0-9_\-]{12,})\b/
  )
  if (tokenMatch) {
    const val = tokenMatch[1]
    const key = val.startsWith('gh')
      ? 'GITHUB_TOKEN'
      : val.startsWith('glpat-')
        ? 'GITLAB_TOKEN'
        : val.startsWith('xox')
          ? 'SLACK_TOKEN'
          : val.startsWith('AIza')
            ? 'GOOGLE_API_KEY'
            : 'API_KEY'
    return { key, value: val, maskedPreview: maskPreview(val) }
  }

  return null
}

export interface FileLineMatch {
  raw: string
  path: string
  line: number
  col?: number
  startIndex: number
  endIndex: number
}

const FILE_LINE_RE =
  /(?:^|[\s([{"'`])((?:~\/|\/|\.\.?\/|[A-Za-z]:[\\/])?(?:[A-Za-z0-9_.\-]+[\\/])*[A-Za-z0-9_.\-]+\.[A-Za-z0-9]{1,8}):(\d{1,6})(?::(\d{1,5}))?(?=$|[\s)\]}"'`,;])/g

export function findFileLineMatches(lineText: string): FileLineMatch[] {
  if (!lineText || !lineText.includes(':')) return []
  const matches: FileLineMatch[] = []
  FILE_LINE_RE.lastIndex = 0

  let m: RegExpExecArray | null
  while ((m = FILE_LINE_RE.exec(lineText)) !== null) {
    const full = m[0]
    const path = m[1]
    const lineNum = Number.parseInt(m[2], 10)
    const colNum = m[3] ? Number.parseInt(m[3], 10) : undefined
    if (!Number.isFinite(lineNum) || lineNum < 1) continue

    const pathOffset = full.indexOf(path)
    const startIndex = m.index + pathOffset
    const raw = m[3] ? `${path}:${m[2]}:${m[3]}` : `${path}:${m[2]}`

    // Skip URLs like https://host:443 or ws://...
    const prefixCheck = lineText.slice(Math.max(0, startIndex - 8), startIndex)
    if (/https?:\/\/$|wss?:\/\/$/i.test(prefixCheck)) continue

    matches.push({
      raw,
      path,
      line: lineNum,
      col: Number.isFinite(colNum) ? colNum : undefined,
      startIndex,
      endIndex: startIndex + raw.length,
    })
  }
  return matches
}

const PORT_PATTERNS: RegExp[] = [
  /https?:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):(\d{4,5})\b/gi,
  /(?:listening|started|running|serving|bound)\s+(?:on|at)\s+(?:https?:\/\/)?(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\*)?:?(\d{4,5})\b/gi,
  /\bport\s+(\d{4,5})\b/gi,
]

export function detectListeningPorts(text: string): number[] {
  if (!text) return []
  const found = new Set<number>()
  const isTest = (import.meta as any).env?.MODE === 'test'
  const locPort =
    !isTest && typeof window !== 'undefined' && window.location?.port
      ? Number.parseInt(window.location.port, 10)
      : NaN
  const ignoredPort = Number.isFinite(locPort) ? locPort : 1422
  for (const re of PORT_PATTERNS) {
    re.lastIndex = 0
    let m: RegExpExecArray | null
    while ((m = re.exec(text)) !== null) {
      const port = Number.parseInt(m[1], 10)
      if (
        Number.isFinite(port) &&
        port >= 1024 &&
        port <= 65535 &&
        port !== 1422 &&
        port !== ignoredPort
      ) {
        found.add(port)
      }
    }
  }
  return Array.from(found)
}
