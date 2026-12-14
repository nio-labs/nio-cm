import { describe, it, expect } from 'vitest'
import {
  detectListeningPorts,
  detectQuickReplies,
  detectSecretAssignment,
  findFileLineMatches,
  parseShellSequences,
} from './useShellIntegration'

describe('parseShellSequences', () => {
  it('parses OSC 133 prompt, command, and exit code sequences', () => {
    const chunk =
      '\x1b]133;A\x07$ ls\r\n\x1b]133;C\x07file.txt\r\n\x1b]133;D;0\x07\x1b]133;D;2\x1b\\'
    expect(parseShellSequences(chunk)).toEqual([
      { type: 'prompt_start' },
      { type: 'command_start' },
      { type: 'command_end', exitCode: 0 },
      { type: 'command_end', exitCode: 2 },
    ])
  })

  it('parses OSC 7 file URLs into local paths', () => {
    const chunk = '\x1b]7;file://myhost/root/nio-labs/nio%20cm\x07'
    expect(parseShellSequences(chunk)).toEqual([
      { type: 'cwd', cwd: '/root/nio-labs/nio cm' },
    ])

    const winChunk = '\x1b]7;file://localhost/C:/Users/dev/project\x1b\\'
    expect(parseShellSequences(winChunk)).toEqual([
      { type: 'cwd', cwd: 'C:/Users/dev/project' },
    ])
  })
})

describe('detectQuickReplies', () => {
  it('returns yes/no chips for standard confirmation prompts', () => {
    const opts = detectQuickReplies('Apply changes to main.rs? [y/n]')
    expect(opts.map((o) => o.label)).toEqual(['Yes (y)', 'No (n)', 'Enter', 'Abort ^C'])
  })

  it('returns numbered TUI chips when 1/2/3 menu options are present', () => {
    const opts = detectQuickReplies('Allow tool?\n1. Yes\n2. Yes, always\n3. No')
    expect(opts.map((o) => o.label)).toEqual(['1', '2', '3', '↑', '↓', 'Enter', 'Esc', 'Abort ^C'])
  })
})

describe('detectSecretAssignment', () => {
  it('detects KEY=VALUE secret assignments and standalone API tokens', () => {
    const env = detectSecretAssignment('export OPENAI_API_KEY=sk-proj-1234567890abcdef')
    expect(env?.key).toBe('OPENAI_API_KEY')
    expect(env?.value).toBe('sk-proj-1234567890abcdef')
    expect(env?.maskedPreview).toBe('sk-p…cdef')

    const gh = detectSecretAssignment('token: ghp_1234567890abcdef1234')
    expect(gh?.key).toBe('GITHUB_TOKEN')
    expect(gh?.value).toBe('ghp_1234567890abcdef1234')

    expect(detectSecretAssignment('API_KEY=[REDACTED]')).toBeNull()
  })
})

describe('findFileLineMatches', () => {
  it('extracts file:line and file:line:col stack-trace locations', () => {
    const hits = findFileLineMatches('  --> server/src/main.rs:42:10 and web/src/App.vue:18')
    expect(hits.map((h) => ({ path: h.path, line: h.line, col: h.col }))).toEqual([
      { path: 'server/src/main.rs', line: 42, col: 10 },
      { path: 'web/src/App.vue', line: 18, col: undefined },
    ])
  })

  it('ignores URLs and plain timestamps', () => {
    expect(findFileLineMatches('Listening on http://127.0.0.1:1422 at 15:11:31')).toEqual([])
  })
})

describe('detectListeningPorts', () => {
  it('detects dev server and listening ports while ignoring 1422', () => {
    expect(detectListeningPorts('  ➜  Local:   http://localhost:5174/\nListening on 0.0.0.0:8080')).toEqual([
      5174, 8080,
    ])
    expect(detectListeningPorts('Server running on port 3000 and http://127.0.0.1:1422')).toEqual([3000])
  })
})
