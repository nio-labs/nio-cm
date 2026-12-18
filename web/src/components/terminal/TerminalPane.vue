<script setup lang="ts">
import { ref, onMounted, onUnmounted, watch, computed, nextTick, defineAsyncComponent } from 'vue'
import { Terminal } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { Unicode11Addon } from '@xterm/addon-unicode11'
import '@xterm/xterm/css/xterm.css'
import type { TerminalPane } from '../../types'
import { useGridStore } from '../../stores/gridStore'
import { useDeskStore, deskRoleMeta, inferDeskRole } from '../../stores/deskStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useQueueStore } from '../../stores/queueStore'
import { useTunnelStore } from '../../stores/tunnelStore'
import { useAlertStore } from '../../stores/alertStore'
import { useWebSocket } from '../../composables/useWebSocket'
import { detectListeningPorts, detectQuickReplies, detectSecretAssignment, findFileLineMatches, parseShellSequences, type DetectedSecret } from '../../composables/useShellIntegration'
import { detectDangerousCommand, type GuardrailMatch } from '../../composables/useCommandGuardrails'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import AppModal from '../ui/AppModal.vue'
const CodeEditorModal = defineAsyncComponent(() => import('./CodeEditorModal.vue'))
import PaneBlocksView, { type CommandBlock } from './PaneBlocksView.vue'
import DiffReviewModal from './DiffReviewModal.vue'
import { ArrowsPointingOutIcon, ArrowsPointingInIcon, XMarkIcon, CpuChipIcon, CommandLineIcon, FolderOpenIcon, EllipsisHorizontalIcon, ChevronDownIcon, ChevronUpIcon, ClipboardDocumentIcon, ClipboardIcon, CodeBracketIcon } from '@heroicons/vue/24/outline'

const props = defineProps<{
  pane: TerminalPane
  index: number
}>()

const gridStore = useGridStore()
const deskStore = useDeskStore()
const settingsStore = useSettingsStore()
const queueStore = useQueueStore()
const ws = useWebSocket()
const activeDeskId = computed(() => props.pane.deskId || 'local')
const activeDeskRole = computed(() => inferDeskRole(deskStore.getDesk(activeDeskId.value)))
const roleMeta = computed(() => deskRoleMeta(activeDeskRole.value))

const terminalEl = ref<HTMLElement | null>(null)
let term: Terminal | null = null
let fitAddon: FitAddon | null = null
let resizeObserver: ResizeObserver | null = null
let unbindOutput: (() => void) | null = null
let unbindExit: (() => void) | null = null
let unbindCwd: (() => void) | null = null
let nioExitWasInterrupted = false
let spawnPty: () => Promise<void> = async () => {}

type PaneRunStatus = 'idle' | 'running' | 'needs_input' | 'done' | 'error'
const paneStatus = ref<PaneRunStatus>('idle')
const lastPromptTail = ref('')
const quickRepliesDismissed = ref(false)
const quickReplies = computed(() =>
  paneStatus.value === 'needs_input' && !quickRepliesDismissed.value
    ? detectQuickReplies(lastPromptTail.value)
    : []
)

const detectedSecret = ref<DetectedSecret | null>(null)
const vaultSaveStatus = ref('')
const pendingGuardrail = ref<{ match: GuardrailMatch; enterData: string } | null>(null)

function confirmGuardedExecution() {
  if (!pendingGuardrail.value) return
  const { match, enterData } = pendingGuardrail.value
  pendingGuardrail.value = null
  recordSubmittedCommand(match.command)
  typedLineBuffer = ''
  ws.sendCommand(
    'pty_write',
    { sessionId: props.pane.sessionId, data: enterData },
    activeDeskId.value
  ).catch((err) => console.error('pty_write error:', err))
}

function cancelGuardedExecution() {
  pendingGuardrail.value = null
  typedLineBuffer = ''
  ws.sendCommand(
    'pty_write',
    { sessionId: props.pane.sessionId, data: '\x15' },
    activeDeskId.value
  ).catch(() => {})
}
const detectedPorts = ref<number[]>([])
const tunnelStore = useTunnelStore()
const alertStore = useAlertStore()

async function resolveTunnelLocalPort(port: number): Promise<number> {
  if (activeDeskId.value === 'local') return port
  const desk = deskStore.getDesk(activeDeskId.value)
  const existing = tunnelStore.findForward(desk.id, port)
  if (existing) return existing.local_port
  try {
    const created = await tunnelStore.startForward({
      deskId: desk.id,
      remoteUrl: desk.url,
      token: desk.token,
      remotePort: port,
      localPort: port,
    })
    return created?.local_port || port
  } catch {
    return port
  }
}

async function openInlinePortPreview(port: number) {
  const localPort = await resolveTunnelLocalPort(port)
  gridStore.openPreview(
    {
      kind: 'web',
      title: `localhost:${localPort}`,
      url: `http://127.0.0.1:${localPort}`,
    },
    activeDeskId.value
  )
}

function openFileOrEditor(filePath: string, line?: number) {
  const lower = filePath.toLowerCase()
  if (/\.(png|jpe?g|webp|gif|svg)$/.test(lower)) {
    gridStore.openPreview(
      {
        kind: 'image',
        title: filePath.split(/[/\\]/).pop() || filePath,
        filePath,
      },
      activeDeskId.value
    )
    return
  }
  if (/\.md$/.test(lower)) {
    gridStore.openPreview(
      {
        kind: 'markdown',
        title: filePath.split(/[/\\]/).pop() || filePath,
        filePath,
      },
      activeDeskId.value
    )
    return
  }
  editorInitialFile.value = filePath
  editorInitialLine.value = line
  showCodeEditorModal.value = true
}

async function openOrTunnelPort(port: number) {
  if (activeDeskId.value === 'local') {
    window.open(`http://127.0.0.1:${port}`, '_blank', 'noopener')
    return
  }
  const desk = deskStore.getDesk(activeDeskId.value)
  const existing = tunnelStore.findForward(desk.id, port)
  if (existing) {
    window.open(`http://127.0.0.1:${existing.local_port}`, '_blank', 'noopener')
    return
  }
  try {
    const created = await tunnelStore.startForward({
      deskId: desk.id,
      remoteUrl: desk.url,
      token: desk.token,
      remotePort: port,
      localPort: port,
    })
    const localPort = created?.local_port || port
    window.open(`http://127.0.0.1:${localPort}`, '_blank', 'noopener')
  } catch {
    window.open(`http://127.0.0.1:${port}`, '_blank', 'noopener')
  }
}

async function saveDetectedSecretToVault() {
  const sec = detectedSecret.value
  if (!sec) return
  const rawCwd = (props.pane.cwd || '').replace(/[/\\]+$/, '')
  const project = rawCwd.split(/[/\\]/).filter(Boolean).pop() || 'default'
  try {
    const existingRes = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/vault'))
    const existingData = await existingRes.json()
    const currentEntries =
      existingData?.ok && existingData?.projects?.[project] && typeof existingData.projects[project] === 'object'
        ? { ...existingData.projects[project] }
        : {}
    currentEntries[sec.key] = sec.value

    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/vault'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ project, entries: currentEntries }),
    })
    const data = await res.json()
    if (data?.ok) {
      vaultSaveStatus.value = `Saved ${sec.key} to ${project}`
      setTimeout(() => {
        detectedSecret.value = null
        vaultSaveStatus.value = ''
      }, 1800)
    }
  } catch {}
}

function sendQuickReply(seq: string) {
  quickRepliesDismissed.value = true
  lastPromptTail.value = ''
  if (!props.pane.sessionId) return
  paneStatus.value = 'running'
  ws.sendCommand('pty_write', { sessionId: props.pane.sessionId, data: seq }, activeDeskId.value).catch(() => {})
  term?.focus()
}
const isDragOver = ref(false)
const uploadingFile = ref(false)
const showBlocksView = ref(false)
const commandBlocks = ref<CommandBlock[]>([])
const showShareModal = ref(false)
const showDiffModal = ref(false)
const shareReadOnly = ref(true)
const shareTtlMinutes = ref(60)
const activeShares = ref<Array<{ share_id: string; token: string; read_only: boolean; expires_at_ms: number }>>([])
const shareStatusMsg = ref('')

function buildShareUrl(grant: { share_id: string; token: string }): string {
  const base = window.location.origin
  return `${base}/?share=${encodeURIComponent(grant.share_id)}&st=${encodeURIComponent(grant.token)}`
}

async function fetchSharesForPane() {
  try {
    const url = deskStore.deskHttpUrl(
      activeDeskId.value,
      `/api/shares?session_id=${encodeURIComponent(props.pane.sessionId)}`
    )
    const res = await fetch(url)
    const data = await res.json()
    if (data?.ok && Array.isArray(data.shares)) {
      activeShares.value = data.shares
    }
  } catch (_) {}
}

function openShareModal() {
  showPaneMenu.value = false
  shareStatusMsg.value = ''
  showShareModal.value = true
  fetchSharesForPane()
}

async function createShareLink() {
  shareStatusMsg.value = ''
  try {
    const url = deskStore.deskHttpUrl(activeDeskId.value, '/api/shares')
    const res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        session_id: props.pane.sessionId,
        title: `${props.pane.title} (${deskStore.deskLabel(activeDeskId.value)})`,
        read_only: shareReadOnly.value,
        ttl_minutes: shareTtlMinutes.value,
      }),
    })
    const data = await res.json()
    if (data?.ok && data.share) {
      const link = buildShareUrl(data.share)
      await navigator.clipboard?.writeText(link).catch(() => {})
      shareStatusMsg.value = 'Share link created & copied to clipboard.'
      await fetchSharesForPane()
    }
  } catch (_) {
    shareStatusMsg.value = 'Failed to create share link.'
  }
}

async function revokeShareLink(shareId: string) {
  try {
    const url = deskStore.deskHttpUrl(activeDeskId.value, `/api/shares/${encodeURIComponent(shareId)}`)
    await fetch(url, { method: 'DELETE' })
    activeShares.value = activeShares.value.filter((s) => s.share_id !== shareId)
  } catch (_) {}
}

async function copyShareUrl(grant: { share_id: string; token: string }) {
  try {
    await navigator.clipboard.writeText(buildShareUrl(grant))
    shareStatusMsg.value = 'Copied share URL.'
  } catch (_) {}
}
let typedLineBuffer = ''
let activeBlockId: string | null = null
let statusTimer: ReturnType<typeof setTimeout> | null = null
let runningStartedAt = 0
let pendingWriteBuffer = ''
let pendingWriteRaf: number | null = null

function scheduleTerminalWrite(text: string) {
  pendingWriteBuffer += text
  if (pendingWriteRaf !== null) return
  pendingWriteRaf = requestAnimationFrame(() => {
    pendingWriteRaf = null
    if (!term || !pendingWriteBuffer) return
    const chunk = pendingWriteBuffer
    pendingWriteBuffer = ''
    term.write(chunk)
  })
}

function finalizeActiveBlock(forcedStatus?: 'error' | 'done' | 'success', exitCode?: number) {
  if (!activeBlockId) return
  const blk = commandBlocks.value.find((b) => b.id === activeBlockId)
  if (blk && blk.status === 'running') {
    blk.durationMs = Math.max(1, Date.now() - blk.startedAt)
    if (exitCode !== undefined) {
      blk.exitCode = exitCode
    }
    if (forcedStatus) {
      blk.status = forcedStatus
    } else if (/error\[|FAILED|panic:|command not found|not recognized|fatal:/i.test(blk.output)) {
      blk.status = 'error'
    } else {
      blk.status = 'done'
    }
  }
  activeBlockId = null
}

function recordSubmittedCommand(rawCmd: string) {
  const cmd = rawCmd.trim()
  if (!cmd) return
  const sec = detectSecretAssignment(cmd)
  if (sec) {
    detectedSecret.value = sec
    vaultSaveStatus.value = ''
  }
  finalizeActiveBlock()
  const id = `blk-${Date.now()}-${Math.floor(Math.random() * 1000)}`
  commandBlocks.value.push({
    id,
    command: cmd,
    cwd: props.pane.cwd || '~',
    startedAt: Date.now(),
    status: 'running',
    output: '',
    collapsed: false,
  })
  if (commandBlocks.value.length > 50) {
    commandBlocks.value.shift()
  }
  activeBlockId = id

  // Persist to Cross-Desk Command History (Ctrl+H)
  fetch(deskStore.deskHttpUrl('local', '/api/history'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      command: cmd,
      cwd: props.pane.cwd || '~',
      desk_id: activeDeskId.value,
      desk_name: deskStore.desks.find((d) => d.id === activeDeskId.value)?.name || activeDeskId.value,
      status: 'running',
    }),
  }).catch(() => {})
}

async function handleRerunBlock(command: string, targetDeskId?: string) {
  if (!targetDeskId || targetDeskId === activeDeskId.value) {
    showBlocksView.value = false
    recordSubmittedCommand(command)
    await ws.sendCommand(
      'pty_write',
      { sessionId: props.pane.sessionId, data: `${command}\r` },
      activeDeskId.value
    )
    handleFocus()
    return
  }
  const spawned = gridStore.addShellPane(undefined, targetDeskId)
  if (spawned) {
    showBlocksView.value = false
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        { sessionId: spawned.sessionId, data: `${command}\r` },
        targetDeskId
      ).catch(() => {})
    }, 800)
  }
}

function notifyPaneEvent(title: string, body: string) {
  if (typeof window === 'undefined' || !('Notification' in window)) return
  if (document.visibilityState === 'visible' && isFocused.value) return
  if (Notification.permission === 'granted') {
    new Notification(title, { body })
  } else if (Notification.permission === 'default') {
    Notification.requestPermission().then((perm) => {
      if (perm === 'granted') {
        new Notification(title, { body })
      }
    }).catch(() => {})
  }
}

async function handleFileDrop(ev: DragEvent) {
  isDragOver.value = false
  const files = ev.dataTransfer?.files
  if (!files || files.length === 0) return
  uploadingFile.value = true
  try {
    const uploadedPaths: string[] = []
    for (const file of Array.from(files)) {
      const params = new URLSearchParams({ name: file.name })
      if (props.pane.cwd && props.pane.cwd !== '~') {
        params.set('cwd', props.pane.cwd)
      }
      const url = deskStore.deskHttpUrl(activeDeskId.value, `/api/files?${params.toString()}`)
      const res = await fetch(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: file,
      })
      const data = await res.json()
      if (data?.ok && data.path) {
        uploadedPaths.push(data.path.includes(' ') ? `"${data.path}"` : data.path)
      }
    }
    if (uploadedPaths.length > 0) {
      await ws.sendCommand(
        'pty_write',
        { sessionId: props.pane.sessionId, data: `${uploadedPaths.join(' ')} ` },
        activeDeskId.value
      )
      handleFocus()
    }
  } catch (err) {
    console.error('Drop upload failed:', err)
  } finally {
    uploadingFile.value = false
  }
}

function fitTerminalAndNotifyPty() {
  if (!fitAddon || !term) return

  try {
    fitAddon.fit()
    // FitAddon reserves 15px for overlay scrollbars; our scrollbar is only 6px.
    // Measure the rendered cells to reclaim the unused gutter without private xterm APIs.
    const element = term.element
    const screen = element?.querySelector<HTMLElement>('.xterm-screen')
    const viewport = element?.querySelector<HTMLElement>('.xterm-viewport')
    if (element && screen && viewport && terminalEl.value) {
      const cellWidth = screen.getBoundingClientRect().width / term.cols
      const padding = getComputedStyle(element)
      const scrollbarWidth = viewport.offsetWidth - viewport.clientWidth
        || parseFloat(getComputedStyle(viewport, '::-webkit-scrollbar').width) || 6
      const availableWidth = terminalEl.value.clientWidth
        - parseFloat(padding.paddingLeft) - parseFloat(padding.paddingRight) - scrollbarWidth
      if (cellWidth > 0) {
        term.resize(Math.max(2, Math.floor(availableWidth / cellWidth)), term.rows)
      }
    }
    ws.sendCommand(
      'pty_resize',
      {
        sessionId: props.pane.sessionId,
        cols: term.cols,
        rows: term.rows,
      },
      activeDeskId.value
    ).catch(() => {})
  } catch (_) {}
}

function matchNioHeaderToTerminalTheme(data: string): string {
  const headerBackgrounds = [
    '238;238;238', '35;36;49', '21;34;51', '25;39;31', '48;28;39',
    '48;50;64', '55;61;73', '11;54;65', '48;49;43', '38;39;43',
  ]

  for (const color of headerBackgrounds) {
    data = data.replaceAll(`\x1b[48;2;${color}m`, '\x1b[48;5;16m')
  }
  data = data
    .replaceAll('\x1b[38;2;51;51;51m', '\x1b[38;5;17m')
    .replaceAll('\x1b[38;2;230;230;230m', '\x1b[38;5;17m')
  return data
}

const isFocused = computed(() => gridStore.focusedPaneId === props.pane.id)
const isZoomed = computed(() => gridStore.zoomedPaneId === props.pane.id)

const showCwdModal = ref(false)
const showCodeEditorModal = ref(false)
const editorInitialFile = ref<string | undefined>(undefined)
const editorInitialLine = ref<number | undefined>(undefined)
const showPaneMenu = ref(false)
const showAgentMenu = ref(false)
const showContinueMenu = ref(false)
const showDeskMenu = ref(false)
const isFooterCollapsed = ref(false)
const isStarting = ref(true)
const paneMenuRoot = ref<HTMLElement | null>(null)
const agentMenuRoot = ref<HTMLElement | null>(null)
const continueMenuRoot = ref<HTMLElement | null>(null)
const deskMenuRoot = ref<HTMLElement | null>(null)
const continueMenuPopup = ref<HTMLElement | null>(null)
const deskMenuPopup = ref<HTMLElement | null>(null)
const continueMenuStyle = ref<Record<string, string>>({})
const deskMenuStyle = ref<Record<string, string>>({})

function anchoredUpStyle(root: HTMLElement | null, minWidthPx = 176): Record<string, string> {
  if (!root) return {}
  const rect = root.getBoundingClientRect()
  const left = Math.max(8, Math.min(rect.left, window.innerWidth - minWidthPx - 8))
  const bottom = Math.max(8, window.innerHeight - rect.top + 4)
  return { left: `${left}px`, bottom: `${bottom}px` }
}

function toggleContinueMenu() {
  showContinueMenu.value = !showContinueMenu.value
  if (showContinueMenu.value) {
    showDeskMenu.value = false
    continueMenuStyle.value = anchoredUpStyle(continueMenuRoot.value, 184)
  }
}

function toggleDeskMenu() {
  showDeskMenu.value = !showDeskMenu.value
  if (showDeskMenu.value) {
    showContinueMenu.value = false
    deskMenuStyle.value = anchoredUpStyle(deskMenuRoot.value, 176)
  }
}
const cwdInput = ref('')
const cwdDirs = ref<string[]>([])
const cwdLoading = ref(false)
const cwdFilter = ref('')

function openFolderPicker() {
  showPaneMenu.value = false
  cwdInput.value = props.pane.cwd || ''
  showCwdModal.value = true
}

function togglePaneZoom() {
  showPaneMenu.value = false
  gridStore.toggleZoom(props.pane.id)
}

function closeMenuOnOutsidePointer(event: PointerEvent) {
  if (!paneMenuRoot.value?.contains(event.target as Node)) {
    showPaneMenu.value = false
  }
  if (!agentMenuRoot.value?.contains(event.target as Node)) {
    showAgentMenu.value = false
  }
  if (!continueMenuRoot.value?.contains(event.target as Node) && !continueMenuPopup.value?.contains(event.target as Node)) {
    showContinueMenu.value = false
  }
  if (!deskMenuRoot.value?.contains(event.target as Node) && !deskMenuPopup.value?.contains(event.target as Node)) {
    showDeskMenu.value = false
  }
}

watch([showPaneMenu, showAgentMenu, showContinueMenu, showDeskMenu], ([paneOpen, agentOpen, continueOpen, deskOpen]) => {
  if (paneOpen || agentOpen || continueOpen || deskOpen) window.addEventListener('pointerdown', closeMenuOnOutsidePointer)
  else window.removeEventListener('pointerdown', closeMenuOnOutsidePointer)
})

const switchableAgentOptions = computed(() => {
  const list = settingsStore.availableAgents
    .filter((a) => a.id !== 'custom')
    .map((a) => ({ id: a.id, label: a.label, command: a.command }))
  const customCmd = settingsStore.customAgentCommand.trim()
  if (customCmd) {
    list.push({ id: 'custom', label: `Custom (${customCmd})`, command: customCmd })
  }
  const shellCmd = settingsStore.shellCommandForOs(deskStore.getDesk(activeDeskId.value).os)
  list.push({ id: 'shell', label: `Standard Shell (${shellCmd})`, command: shellCmd })
  return list
})

const continueAgentOptions = computed(() => {
  return settingsStore.availableAgents
    .filter((a) => a.id !== 'custom' && a.command !== props.pane.shell)
    .map((a) => ({ id: a.id, label: a.shortLabel, command: a.command }))
})

function extractTerminalContext(maxLines = 40, maxChars = 800): string {
  if (!term) return ''
  const buf = term.buffer.active
  const start = Math.max(0, buf.length - maxLines)
  const noisePatterns = [
    /^[\s─│╭╮╰╯┌┐└┘┃▀▄█▌▐░▒▓╹╺╸=·•]+$/,
    /^([>›❯$#]|🤖\s*(nio|queue|edit)>)$/i,
    /^~$/,
    /\? for shortcuts/i,
    /esc to dismiss/i,
    /Press Shift\+Tab/i,
    /Auto mode:/i,
    /Antigravity CLI/i,
    /Google AI (Pro|Ultra|Free)/i,
    /Gemini \d/i,
    /Queued \d+ · Enter queues/i,
    /^\[BUILD\]|^\[PLAN\]|^\[ASK\]/,
    /^Session ID\s*:/i,
    /^Mode:\s*(Build|Plan|Ask)/i,
    /^Approval:/i,
    /^Project tools are available/i,
    /^Type : or \/ for commands/i,
    /^\[NioAI Bridge\]/i,
    /^🤖\s*Nio\s*·\s*model/i,
    /^✓\s*(Thought completed|Finished)/i,
    /^Handoff from .+ Recent session context:/i,
    /^\S+@\S+\.\S+/,
    /ctrl\+p commands/i,
    /Getting started/i,
    /OpenCode includes free models/i,
    /so you can start immediately/i,
    /Connect from 75\+ providers/i,
    /use other models, including/i,
    /Claude, GPT, Gemini etc/i,
    /Connect provider \/connect/i,
    /^▣?\s*(Build|Plan)\s*·/i,
    /^Ask anything/i,
  ]
  const lines: string[] = []
  let inThinking = false
  for (let i = start; i < buf.length; i++) {
    const raw = buf.getLine(i)?.translateToString(true)
    if (!raw) continue
    const cleaned = raw
      .replace(/^[│┃|\s]+|[│┃|\s]+$/g, '')
      .replace(/\s+/g, ' ')
      .trim()
    if (!cleaned) continue
    if (/^(💭\s*)?Thinking:?$/i.test(cleaned)) {
      inThinking = true
      continue
    }
    if (inThinking) {
      if (/^✓\s*Thought completed/i.test(cleaned) || /^🤖\s*nio:/i.test(cleaned)) {
        inThinking = false
        if (/^✓\s*Thought completed/i.test(cleaned)) continue
      } else {
        continue
      }
    }
    if (noisePatterns.some((re) => re.test(cleaned))) continue
    if (lines[lines.length - 1] !== cleaned) {
      lines.push(cleaned)
    }
  }
  const joined = lines.slice(-10).join(' | ')
  return joined.length > maxChars ? joined.slice(-maxChars) : joined
}

function openHandoffModal() {
  showContinueMenu.value = false
  const fromLabel = settingsStore.agentLabelForCommand(props.pane.shell)
  window.dispatchEvent(
    new CustomEvent('nio:open-handoff', {
      detail: {
        paneId: props.pane.id,
        fromAgent: fromLabel,
        cwd: props.pane.cwd,
        context: extractTerminalContext(),
      },
    })
  )
}

async function continueToAgent(command: string) {
  showContinueMenu.value = false
  if (command === props.pane.shell) return
  const fromLabel = settingsStore.agentLabelForCommand(props.pane.shell)
  const toLabel = settingsStore.agentLabelForCommand(command)
  const contextSnippet = extractTerminalContext()
  let handoffPrompt = ''
  let dataId = ''

  if (contextSnippet) {
    try {
      const saved = await ws.sendCommand(
        'save_handoff',
        {
          fromAgent: fromLabel,
          toAgent: toLabel,
          cwd: props.pane.cwd,
          context: contextSnippet,
        },
        activeDeskId.value
      )
      dataId = saved?.data_id || ''
    } catch (_) {}
    handoffPrompt = dataId
      ? command === 'nio'
        ? `Continue task [handoff data_id=${dataId}] from ${fromLabel} in ${props.pane.cwd}. Call mcp__niocm__get_handoff(data_id="${dataId}") to load prior context.`
        : `Continue task [handoff data_id=${dataId}] from ${fromLabel} in ${props.pane.cwd || '~'}. Read ${(props.pane.cwd || '~').replace(/\/$/, '')}/.nio/handoffs/${dataId}.json directly to load prior context (do not search the filesystem).`
      : `Handoff from ${fromLabel} in ${props.pane.cwd}. Recent session context: ${contextSnippet}`
  }

  try {
    await ws.sendCommand('pty_kill', { sessionId: props.pane.sessionId }, activeDeskId.value)
  } catch (_) {}

  const bridgeArgs = command === 'nio' || !handoffPrompt
    ? undefined
    : ['bridge', 'run', '--interactive', '--agent', command, '--goal', handoffPrompt]
  gridStore.switchPaneAgent(props.pane.id, command, bridgeArgs)
  term?.reset()
  const label = dataId ? `${dataId} (${fromLabel} -> ${toLabel})` : `${fromLabel} -> ${toLabel}`
  term?.write(`\x1b[36m[NioAI Bridge] Continuing ${label}...\x1b[0m\r\n`)
  await nextTick()
  await spawnPty()

  if (command === 'nio' && handoffPrompt) {
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        {
          sessionId: props.pane.sessionId,
          data: `${handoffPrompt}\r`,
        },
        activeDeskId.value
      ).catch(() => {})
    }, 1500)
  }
}

async function switchToAgent(command: string) {
  showAgentMenu.value = false
  if (command === props.pane.shell) return
  try {
    await ws.sendCommand('pty_kill', { sessionId: props.pane.sessionId }, activeDeskId.value)
  } catch (_) {}
  gridStore.switchPaneAgent(props.pane.id, command)
  term?.reset()
  await nextTick()
  spawnPty()
}

async function switchToDesk(nextDeskId: string) {
  showDeskMenu.value = false
  const prevDeskId = activeDeskId.value
  if (nextDeskId === prevDeskId) return
  try {
    await ws.sendCommand('pty_kill', { sessionId: props.pane.sessionId }, prevDeskId)
  } catch (_) {}
  gridStore.switchPaneDesk(props.pane.id, nextDeskId)
  ws.connect(nextDeskId)
  bindDeskEvents()
  term?.reset()
  term?.write(`\x1b[36m[Multi-Desk] Switched pane to ${deskStore.deskLabel(nextDeskId)}...\x1b[0m\r\n`)
  await nextTick()
  const connRef = ws.isConnected(nextDeskId)
  if (connRef.value) {
    spawnPty()
  } else {
    const unwatch = watch(connRef, (val) => {
      if (val) {
        spawnPty()
        unwatch()
      }
    })
  }
}

async function fetchDirs(path: string) {
  cwdLoading.value = true
  try {
    const res = await ws.sendCommand('list_dirs', { path }, activeDeskId.value)
    cwdDirs.value = res.dirs || []
    cwdInput.value = res.current || path
  } catch (e) {
  } finally {
    cwdLoading.value = false
  }
}

watch(showCwdModal, (v) => {
  if (v) {
    cwdFilter.value = ''
    fetchDirs(cwdInput.value)
  }
})

const filteredDirs = computed(() => {
  if (!cwdFilter.value) return cwdDirs.value
  return cwdDirs.value.filter(d => d.toLowerCase().includes(cwdFilter.value.toLowerCase()))
})

function selectDir(d: string) {
  if (d === '..') {
    const parts = cwdInput.value.replace(/\/$/, '').split('/')
    parts.pop()
    cwdInput.value = parts.join('/') || '/'
  } else {
    cwdInput.value = cwdInput.value.replace(/\/$/, '') + '/' + d
  }
  cwdFilter.value = ''
  fetchDirs(cwdInput.value)
}

async function changeWorkingDirectory() {
  if (cwdInput.value.trim() && cwdInput.value.trim() !== props.pane.cwd) {
    gridStore.updatePaneCwd(props.pane.id, cwdInput.value.trim())
    // Kill existing PTY
    try {
      await ws.sendCommand('pty_kill', { sessionId: props.pane.sessionId }, activeDeskId.value)
    } catch (e) {}
    term?.reset()
    term?.write(`\x1b[36mRestarting in ${cwdInput.value.trim()}...\x1b[0m\r\n`)
    spawnPty()
  }
  showCwdModal.value = false
}

let bindDeskEvents: () => void = () => {}

onMounted(async () => {
  if (!terminalEl.value) return

  // Connect WebSocket for this pane's Desk
  ws.connect(activeDeskId.value)

  const initialPalette = settingsStore.getActiveTerminalPalette()

  // Initialize Xterm with Google Sans Code font family aligned with nio-de-app
  term = new Terminal({
    fontFamily: settingsStore.terminalFont,
    fontSize: settingsStore.terminalFontSize,
    lineHeight: 1.25,
    cursorBlink: settingsStore.cursorBlink,
    cursorStyle: settingsStore.cursorStyle,
    theme: initialPalette,
    allowProposedApi: true,
  })
  
  term.onSelectionChange(() => {
    if (settingsStore.copyOnSelect && term!.hasSelection()) {
      const text = term!.getSelection()
      if (text) {
        navigator.clipboard.writeText(text).catch(() => {})
      }
    }
  })

  fitAddon = new FitAddon()
  term.loadAddon(fitAddon)
  term.loadAddon(new WebLinksAddon())
  term.loadAddon(new Unicode11Addon())
  term.unicode.activeVersion = '11'

  term.open(terminalEl.value)
  fitAddon.fit()
  const initialFontsReady = document.fonts.ready.then(fitTerminalAndNotifyPty)

  term.attachCustomKeyEventHandler((ev) => {
    if (ev.type === 'keydown' && ev.altKey && !ev.ctrlKey && !ev.metaKey && !ev.shiftKey && ev.key.toLowerCase() === 's') {
      ev.preventDefault()
      void sendContextToAgent()
      return false
    }
    return true
  })

  term.registerLinkProvider({
    provideLinks(bufferLineNumber, callback) {
      if (!term) return callback(undefined)
      const lineText = term.buffer.active.getLine(bufferLineNumber - 1)?.translateToString(true) ?? ''
      const hits = findFileLineMatches(lineText)
      if (hits.length === 0) return callback(undefined)
      callback(
        hits.map((h) => ({
          range: {
            start: { x: h.startIndex + 1, y: bufferLineNumber },
            end: { x: h.endIndex, y: bufferLineNumber },
          },
          text: h.raw,
          activate: () => {
            openFileOrEditor(h.path, h.line)
          },
        }))
      )
    },
  })

  // Watch for theme and font changes and update terminal in real-time
  watch(
    () => [
      settingsStore.terminalTheme,
      settingsStore.terminalFont,
      settingsStore.terminalFontSize,
      settingsStore.cursorStyle,
      settingsStore.cursorBlink
    ],
    () => {
      if (term) {
        term.options.theme = settingsStore.getActiveTerminalPalette()
        term.options.fontFamily = settingsStore.terminalFont
        term.options.fontSize = settingsStore.terminalFontSize
        term.options.cursorStyle = settingsStore.cursorStyle
        term.options.cursorBlink = settingsStore.cursorBlink
        document.fonts.load(`${settingsStore.terminalFontSize}px "${settingsStore.terminalFont}"`)
          .then(fitTerminalAndNotifyPty)
      }
    }
  )

  // Send keystrokes to backend PTY
  term.onData((data) => {
    if (paneStatus.value === 'needs_input') {
      quickRepliesDismissed.value = true
    }
    if (data.includes('\r') || data.includes('\n') || data.includes('\x03')) {
      quickRepliesDismissed.value = true
      lastPromptTail.value = ''
      if (paneStatus.value === 'needs_input') {
        paneStatus.value = 'running'
      }
    }
    if (props.pane.shell === 'nio') {
      if (data === '\x03') {
        nioExitWasInterrupted = true
      } else if (!data.includes('\x03') && data.length > 0) {
        nioExitWasInterrupted = false
      }
    }
    if (data.includes('\r') || data.includes('\n')) {
      const parts = data.split(/\r?\n|\r/)
      const candidate = typedLineBuffer + (parts[0] || '')
      const guarded = detectDangerousCommand(candidate, activeDeskRole.value)
      if (guarded) {
        pendingGuardrail.value = { match: guarded, enterData: data }
        return
      }
    }
    ws.sendCommand(
      'pty_write',
      {
        sessionId: props.pane.sessionId,
        data,
      },
      activeDeskId.value
    ).catch((err) => console.error('pty_write error:', err))
    if (gridStore.broadcastPaneIds.includes(props.pane.id)) {
      for (const peer of gridStore.activePanes) {
        if (
          peer.id !== props.pane.id &&
          peer.kind !== 'app-stream' &&
          gridStore.broadcastPaneIds.includes(peer.id)
        ) {
          if (data.includes('\r') || data.includes('\n')) {
      const parts = data.split(/\r?\n|\r/)
      const candidate = typedLineBuffer + (parts[0] || '')
      const guarded = detectDangerousCommand(candidate, activeDeskRole.value)
      if (guarded) {
        pendingGuardrail.value = { match: guarded, enterData: data }
        return
      }
    }
    ws.sendCommand(
            'pty_write',
            { sessionId: peer.sessionId, data },
            peer.deskId || 'local'
          ).catch(() => {})
        }
      }
    }
    if (data === '\x7f' || data === '\b') {
      typedLineBuffer = typedLineBuffer.slice(0, -1)
    } else if (data === '\x03' || data === '\x15') {
      typedLineBuffer = ''
    } else if (data.includes('\r') || data.includes('\n')) {
      const parts = data.split(/\r?\n|\r/)
      typedLineBuffer += parts[0] || ''
      recordSubmittedCommand(typedLineBuffer)
      typedLineBuffer = ''
    } else if (!data.startsWith('\x1b')) {
      typedLineBuffer += data
    }
    if (paneStatus.value === 'needs_input' || paneStatus.value === 'done' || paneStatus.value === 'error') {
      paneStatus.value = 'idle'
    }
  })

  term.onKey(({ domEvent }) => {
    if (
      props.pane.shell === 'nio'
      && domEvent.ctrlKey
      && domEvent.key.toLowerCase() === 'c'
    ) {
      nioExitWasInterrupted = true
    }
  })

  function focusIfActive() {
    if (isFocused.value && !showCwdModal.value && !showCodeEditorModal.value) {
      requestAnimationFrame(() => term?.focus())
    }
  }

  watch(isStarting, (starting) => {
    if (!starting) focusIfActive()
  })

  watch(
    paneStatus,
    (st, prev) => {
      queueStore.setPaneStatus(props.pane.id, st)
      void alertStore.notifyPaneTransition({
        paneId: props.pane.id,
        paneTitle: props.pane.title,
        deskName: deskStore.deskLabel(activeDeskId.value),
        prevStatus: prev,
        nextStatus: st,
      })
    },
    { immediate: true }
  )

  watch(isFocused, (focused) => {
    if (focused) focusIfActive()
  })

  bindDeskEvents = () => {
    if (unbindOutput) unbindOutput()
    if (unbindCwd) unbindCwd()
    if (unbindExit) unbindExit()
    const deskId = activeDeskId.value

    // Listen for terminal output
    unbindOutput = ws.onEvent('pty_output', (payload) => {
      if (payload.sessionId === props.pane.sessionId && term) {
        const withoutOsc = payload.data
          ? payload.data.replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, '')
          : ''
        const visible = withoutOsc
          ? withoutOsc
              .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '')
              .trim()
          : ''
        if (isStarting.value && visible.length > 0) {
          isStarting.value = false
        }
        if (activeBlockId && visible.length > 0) {
          const blk = commandBlocks.value.find((b) => b.id === activeBlockId)
          if (blk && blk.output.length < 8000) {
            blk.output = (blk.output ? `${blk.output}\n${visible}` : visible).slice(0, 8000)
          }
        }
        if (visible.length > 0) {
          lastPromptTail.value = `${lastPromptTail.value}\n${visible}`.slice(-800)
          const newPorts = detectListeningPorts(visible)
          if (newPorts.length > 0) {
            const merged = [...detectedPorts.value]
            for (const p of newPorts) {
              if (!merged.includes(p)) merged.push(p)
            }
            detectedPorts.value = merged.slice(-3)
          }
          if (!detectedSecret.value) {
            const sec = detectSecretAssignment(visible)
            if (sec) {
              detectedSecret.value = sec
              vaultSaveStatus.value = ''
            }
          }
        }
        if (withoutOsc.includes('\x07')) {
          quickRepliesDismissed.value = false
          paneStatus.value = 'needs_input'
          notifyPaneEvent(
            `${props.pane.title} needs input`,
            `Pane #${props.pane.sequenceId || 1} (${deskStore.deskLabel(activeDeskId.value)})`
          )
        } else if (visible.length > 0) {
          if (paneStatus.value !== 'running') {
            runningStartedAt = Date.now()
          }
          paneStatus.value = 'running'
          if (statusTimer) clearTimeout(statusTimer)
          const lastLine = visible.split(/\r?\n/).pop()?.trim() || ''
          statusTimer = setTimeout(() => {
            finalizeActiveBlock()
            if (paneStatus.value !== 'running') return
            const elapsed = Date.now() - runningStartedAt
            if (/\?\s*$|\[y\/n\]|\(y\/n\)|approve|confirm/i.test(lastLine)) {
              quickRepliesDismissed.value = false
              paneStatus.value = 'needs_input'
              notifyPaneEvent(
                `${props.pane.title} needs confirmation`,
                lastLine.slice(0, 120)
              )
            } else if (elapsed >= 3000) {
              paneStatus.value = 'done'
              notifyPaneEvent(
                `${props.pane.title} finished`,
                `Pane #${props.pane.sequenceId || 1} completed.`
              )
            } else {
              paneStatus.value = 'idle'
            }
          }, 2500)
        }
        if (props.pane.shell === 'nio' && payload.data.includes('[interrupt] Stopping Nio.')) {
          nioExitWasInterrupted = true
        }
        const shellEvents = parseShellSequences(payload.data)
        for (const ev of shellEvents) {
          if (ev.type === 'cwd' && ev.cwd) {
            gridStore.updatePaneCwd(props.pane.id, ev.cwd)
          } else if (ev.type === 'command_end') {
            if (statusTimer) {
              clearTimeout(statusTimer)
              statusTimer = null
            }
            const failed = ev.exitCode !== undefined && ev.exitCode !== 0
            finalizeActiveBlock(failed ? 'error' : 'success', ev.exitCode)
            paneStatus.value = failed ? 'error' : 'idle'
          }
        }
        scheduleTerminalWrite(matchNioHeaderToTerminalTheme(payload.data))
      }
    }, deskId)

    // Keep the footer path in sync with shell built-ins such as `cd`.
    unbindCwd = ws.onEvent('pty_cwd', (payload) => {
      if (payload.sessionId === props.pane.sessionId && typeof payload.cwd === 'string') {
        gridStore.updatePaneCwd(props.pane.id, payload.cwd)
      }
    }, deskId)

    // Listen for exit
    unbindExit = ws.onEvent('pty_exit', async (payload) => {
      if (payload.sessionId === props.pane.sessionId && term) {
        paneStatus.value = payload.exitCode === 0 ? 'done' : 'error'
        if (props.pane.shell === 'nio' && nioExitWasInterrupted) {
          const exitedSessionId = payload.sessionId
          nioExitWasInterrupted = false
          try {
            await ws.sendCommand('pty_kill', { sessionId: exitedSessionId }, deskId)
          } catch (_) {}
          gridStore.switchAgentPaneToShell(props.pane.id)
          term.reset()
          await nextTick()
          spawnPty()
          return
        }
        if (props.pane.shell === 'nio' && payload.code === 0 && !nioExitWasInterrupted) {
          gridStore.closePane(props.pane.id)
          return
        }
        isStarting.value = false
        if (statusTimer) clearTimeout(statusTimer)
        finalizeActiveBlock(payload.code === 0 ? 'done' : 'error')
        paneStatus.value = payload.code === 0 ? 'done' : 'error'
        if (payload.code !== 0) {
          notifyPaneEvent(
            `${props.pane.title} exited (${payload.code})`,
            `Pane #${props.pane.sequenceId || 1} on ${deskStore.deskLabel(activeDeskId.value)}`
          )
        }
        term.write(`\r\n\x1b[90m[Process exited with code ${payload.code}]\x1b[0m\r\n`)
      }
    }, deskId)
  }

  bindDeskEvents()

  // Wait for WS connection, then spawn PTY
  spawnPty = async () => {
    isStarting.value = true
    await initialFontsReady
    const cols = term?.cols || 80
    const rows = term?.rows || 24

    try {
      const isBridgeLaunch = props.pane.args?.[0] === 'bridge'
      await ws.sendCommand(
        'pty_spawn',
        {
          sessionId: props.pane.sessionId,
          shell: isBridgeLaunch ? 'nio' : props.pane.shell,
          args: props.pane.args,
          env: props.pane.env,
          cwd: props.pane.cwd,
          cols,
          rows,
        },
        activeDeskId.value
      )
      focusIfActive()
    } catch (e) {
      isStarting.value = false
      const isAgent = settingsStore.isAgentCommand(props.pane.shell)
      term?.write(`\r\n\x1b[31mFailed to spawn ${isAgent ? 'agent' : 'shell'} (${props.pane.shell}): ${e}\x1b[0m\r\n`)
      if (isAgent) {
        term?.write(
          `\x1b[33mTip: Install '${props.pane.shell}' on this Desk, or switch agent/shell from the pane footer or Settings.\x1b[0m\r\n`
        )
      }
    }
  }

  const deskConn = ws.isConnected(activeDeskId.value)
  if (deskConn.value) {
    spawnPty()
  } else {
    const unwatch = watch(deskConn, (val) => {
      if (val) {
        spawnPty()
        unwatch()
      }
    })
  }

  // Auto-fit on resize with debouncing
  let resizeTimer: any = null
  resizeObserver = new ResizeObserver(() => {
    clearTimeout(resizeTimer)
    resizeTimer = setTimeout(() => {
      if (fitAddon && term) {
        fitTerminalAndNotifyPty()
      }
    }, 120)
  })

  resizeObserver.observe(terminalEl.value)
  window.addEventListener('nio:focus-pane', handleFocusPaneEvent as EventListener)
  window.addEventListener('nio:open-file', handleOpenFileEvent as EventListener)
})

function windowLocationOrigin(): string {
  return typeof window !== 'undefined' ? window.location.origin : ''
}

function handleOpenFileEvent(ev: CustomEvent<{ path?: string; deskId?: string; line?: number }>) {
  if (!isFocused.value || !ev.detail?.path) return
  if (ev.detail.deskId && ev.detail.deskId !== activeDeskId.value) return
  openFileOrEditor(ev.detail.path, ev.detail.line)
}

function handleFocusPaneEvent(ev: CustomEvent<{ paneId?: string }>) {
  if (ev.detail?.paneId === props.pane.id) {
    requestAnimationFrame(() => term?.focus())
  }
}

onUnmounted(() => {
  queueStore.removePaneStatus(props.pane.id)
  window.removeEventListener('pointerdown', closeMenuOnOutsidePointer)
  window.removeEventListener('nio:focus-pane', handleFocusPaneEvent as EventListener)
  window.removeEventListener('nio:open-file', handleOpenFileEvent as EventListener)
  if (statusTimer) clearTimeout(statusTimer)
  if (pendingWriteRaf !== null) {
    cancelAnimationFrame(pendingWriteRaf)
    pendingWriteRaf = null
  }
  pendingWriteBuffer = ''
  if (resizeObserver) resizeObserver.disconnect()
  if (unbindOutput) unbindOutput()
  if (unbindExit) unbindExit()
  if (unbindCwd) unbindCwd()
  if (term) term.dispose()
})

function handleFocus() {
  gridStore.setFocused(props.pane.id)
  term?.focus()
}

const mobileKeys: Array<{ label: string; seq: string; title: string }> = [
  { label: 'Esc', seq: '\x1b', title: 'Escape' },
  { label: 'Tab', seq: '\t', title: 'Tab' },
  { label: '^C', seq: '\x03', title: 'Ctrl+C (Interrupt)' },
  { label: '^D', seq: '\x04', title: 'Ctrl+D (EOF)' },
  { label: '↑', seq: '\x1b[A', title: 'Up Arrow' },
  { label: '↓', seq: '\x1b[B', title: 'Down Arrow' },
  { label: '←', seq: '\x1b[D', title: 'Left Arrow' },
  { label: '→', seq: '\x1b[C', title: 'Right Arrow' },
  { label: '^L', seq: '\x0c', title: 'Clear Screen' },
]

function sendMobileKey(seq: string) {
  if (!props.pane.sessionId) return
  ws.sendCommand('pty_write', { sessionId: props.pane.sessionId, data: seq }, activeDeskId.value).catch(() => {})
  term?.focus()
}

function collectPaneContext(): string {
  if (term?.hasSelection()) {
    const sel = term.getSelection().trim()
    if (sel) return sel.slice(-2000)
  }
  const failed = [...commandBlocks.value].reverse().find((b) => b.status === 'error')
  const latest = failed || commandBlocks.value[commandBlocks.value.length - 1]
  if (latest) {
    const exitPart = latest.exitCode !== undefined ? ` (exit ${latest.exitCode})` : ''
    return `Command: ${latest.command}${exitPart}\n${(latest.output || '').slice(-1500)}`.trim()
  }
  if (!term) return ''
  const buf = term.buffer.active
  const start = Math.max(0, buf.baseY + buf.cursorY - 29)
  const lines: string[] = []
  for (let i = start; i <= buf.baseY + buf.cursorY; i++) {
    const line = buf.getLine(i)?.translateToString(true) ?? ''
    if (line.trim()) lines.push(line)
  }
  return lines.join('\n').slice(-2000)
}

async function sendContextToAgent() {
  showPaneMenu.value = false
  const context = collectPaneContext()
  if (!context) return
  const prompt = `Context from Pane #${props.pane.sequenceId || 1} (${props.pane.cwd || '~'}):\n${context}\n\nPlease inspect and help with this.`

  const existingAgent = gridStore.activePanes.find(
    (p) => p.id !== props.pane.id && settingsStore.isAgentCommand(p.shell)
  )
  if (existingAgent) {
    try {
      await ws.sendCommand(
        'pty_write',
        { sessionId: existingAgent.sessionId, data: `${prompt}\r` },
        existingAgent.deskId || 'local'
      )
      gridStore.setFocused(existingAgent.id)
      return
    } catch (_) {}
  }

  const spawned = gridStore.addAgentPane(undefined, props.pane.cwd, activeDeskId.value)
  if (spawned) {
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        { sessionId: spawned.sessionId, data: `${prompt}\r` },
        spawned.deskId || 'local'
      ).catch(() => {})
    }, 1500)
  }
}

async function copySelectionToDeskClipboard() {
  showPaneMenu.value = false
  const text = (term?.hasSelection() ? term.getSelection() : collectPaneContext()).trim()
  if (!text) return
  const sourceName = deskStore.getDesk(activeDeskId.value).hostname || deskStore.deskLabel(activeDeskId.value)
  const targets = Array.from(new Set(['local', activeDeskId.value]))
  for (const deskId of targets) {
    await fetch(deskStore.deskHttpUrl(deskId, '/api/clipboard'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ content: text, source_desk: sourceName, mask_secrets: true }),
    }).catch(() => {})
  }
}

async function pasteLatestFromDeskClipboard() {
  showPaneMenu.value = false
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/clipboard'))
    const data = await res.json()
    const latest = Array.isArray(data?.items) ? data.items[0] : null
    if (latest?.content && props.pane.sessionId) {
      await ws.sendCommand(
        'pty_write',
        { sessionId: props.pane.sessionId, data: latest.content },
        activeDeskId.value
      )
      term?.focus()
    }
  } catch {}
}
</script>

<template>
  <div
    :data-pane-index="index"
    @click="handleFocus"
    :class="[
      'flex flex-col h-full w-full rounded-md overflow-hidden transition-all border select-none',
      isFocused
        ? roleMeta.focusedBorderClass
        : roleMeta.borderClass
    ]"
    :style="{ backgroundColor: settingsStore.getActiveTerminalPalette().background }"
  >
    <!-- Pane Header -->
    <div 
      class="h-7 px-2.5 bg-card border-b border-border flex items-center justify-between text-xs shrink-0 select-none cursor-pointer"
      :class="{ 'bg-secondary/70': isFocused }"
    >
      <div class="flex items-center gap-2 min-w-0 flex-1 pr-2">
        <!-- Index indicator -->
        <span
          class="px-1 py-0.5 rounded bg-muted/70 font-mono text-[10px] font-semibold text-muted-foreground shrink-0"
          :title="`Pane #${index + 1} (Alt+${index === 9 ? 0 : index + 1})`"
        >
          #{{ index + 1 }}
        </span>
        <span
          v-if="activeDeskRole === 'prod' || activeDeskRole === 'staging' || activeDeskRole === 'sandbox'"
          class="rounded border px-1 py-0 text-[9px] font-semibold tracking-wide shrink-0"
          :class="roleMeta.badgeClass"
          :title="`Desk role: ${roleMeta.label}`"
        >
          {{ roleMeta.shortLabel }}
        </span>

        <!-- Direct Agent / Shell Switcher -->
        <div ref="agentMenuRoot" class="relative min-w-0 flex-1">
          <button
            type="button"
            @click.stop="showAgentMenu = !showAgentMenu"
            @keydown.esc.stop="showAgentMenu = false"
            title="Switch AI agent or shell for this pane"
            :aria-expanded="showAgentMenu"
            class="inline-flex items-center gap-1.5 rounded px-1.5 py-0.5 hover:bg-muted/70 transition-colors min-w-0 max-w-full"
          >
            <CpuChipIcon v-if="settingsStore.isAgentCommand(pane.shell)" class="w-3.5 h-3.5 text-primary shrink-0" />
            <CommandLineIcon v-else class="w-3.5 h-3.5 text-muted-foreground shrink-0" />
            <span class="font-normal text-[11px] truncate text-foreground">{{ pane.title }}</span>
            <span
              v-if="paneStatus !== 'idle'"
              class="h-1.5 w-1.5 rounded-full shrink-0"
              :class="{
                'bg-primary animate-pulse': paneStatus === 'running',
                'bg-amber-500 animate-pulse': paneStatus === 'needs_input',
                'bg-emerald-500': paneStatus === 'done',
                'bg-destructive': paneStatus === 'error',
              }"
              :title="`Status: ${paneStatus.replace('_', ' ')}`"
            ></span>
            <ChevronDownIcon class="w-3 h-3 text-muted-foreground shrink-0" />
          </button>

          <div
            v-if="showAgentMenu"
            class="absolute left-0 top-full z-50 mt-1 min-w-44 rounded-md border border-border bg-card p-1 shadow-lg"
            @pointerdown.stop
            @click.stop
          >
            <button
              v-for="opt in switchableAgentOptions"
              :key="opt.id"
              type="button"
              class="flex w-full items-center justify-between gap-2 rounded px-2 py-1.5 text-left text-[11px] hover:bg-muted"
              :class="pane.shell === opt.command ? 'bg-primary/10 text-primary font-medium' : 'text-foreground'"
              @click="switchToAgent(opt.command)"
            >
              <span class="truncate">{{ opt.label }}</span>
              <span v-if="pane.shell === opt.command" class="text-[10px]">✓</span>
            </button>
          </div>
        </div>

      </div>

      <!-- Action buttons -->
      <div class="flex items-center gap-1 shrink-0">
        <span
          class="hidden sm:inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[9px] text-muted-foreground font-mono"
          :title="`Desk: ${deskStore.deskLabel(activeDeskId)}`"
        >
          <span class="h-1.5 w-1.5 rounded-full" :class="ws.isConnected(activeDeskId).value ? 'bg-emerald-500' : 'bg-amber-500'"></span>
          <span>{{ deskStore.deskLabel(activeDeskId) }}</span>
        </span>
        <button
          type="button"
          @click.stop="showBlocksView = !showBlocksView"
          title="Toggle Command &amp; Agent Blocks"
          class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-medium transition-colors"
          :class="showBlocksView ? 'bg-primary/15 text-primary' : 'text-muted-foreground hover:bg-muted/70 hover:text-foreground'"
        >
          <span>Blocks</span>
          <span v-if="commandBlocks.length > 0" class="rounded bg-muted px-1 text-[9px] tabular-nums">{{ commandBlocks.length }}</span>
        </button>

        <div ref="paneMenuRoot" class="relative">
          <Button
            variant="ghost"
            size="icon"
            @click.stop="showPaneMenu = !showPaneMenu"
            @keydown.esc.stop="showPaneMenu = false"
            title="Pane actions"
            :aria-expanded="showPaneMenu"
            class="h-5 w-5 text-muted-foreground hover:text-foreground"
          >
            <EllipsisHorizontalIcon class="w-3.5 h-3.5" />
          </Button>

          <div
            v-if="showPaneMenu"
            class="absolute right-0 top-full z-50 mt-1 min-w-40 rounded-md border border-border bg-card p-1 shadow-lg"
            @pointerdown.stop
            @click.stop
          >
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="openFolderPicker"
            >
              <FolderOpenIcon class="h-3.5 w-3.5 text-muted-foreground" />
              Change folder
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="togglePaneZoom"
            >
              <ArrowsPointingInIcon v-if="isZoomed" class="h-3.5 w-3.5 text-primary" />
              <ArrowsPointingOutIcon v-else class="h-3.5 w-3.5 text-muted-foreground" />
              {{ isZoomed ? 'Restore grid' : 'Fullscreen pane' }}
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="openShareModal"
            >
              <ChevronUpIcon class="h-3.5 w-3.5 text-muted-foreground" />
              Share live link
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="sendContextToAgent"
            >
              <CpuChipIcon class="h-3.5 w-3.5 text-primary" />
              Send to Agent (Alt+S)
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="copySelectionToDeskClipboard"
            >
              <ClipboardDocumentIcon class="h-3.5 w-3.5 text-muted-foreground" />
              Copy to Desk Clipboard
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="pasteLatestFromDeskClipboard"
            >
              <ClipboardIcon class="h-3.5 w-3.5 text-muted-foreground" />
              Paste Desk Clipboard
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showPaneMenu = false; gridStore.toggleLockPane(pane.id)"
            >
              <CommandLineIcon class="h-3.5 w-3.5" :class="pane.locked ? 'text-amber-500' : 'text-muted-foreground'" />
              {{ pane.locked ? 'Unlock Pane' : 'Lock / Pin Pane' }}
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showPaneMenu = false; gridStore.toggleBroadcastPane(pane.id)"
            >
              <CommandLineIcon class="h-3.5 w-3.5" :class="gridStore.broadcastPaneIds.includes(pane.id) ? 'text-amber-500' : 'text-muted-foreground'" />
              {{ gridStore.broadcastPaneIds.includes(pane.id) ? 'Leave Broadcast Input' : 'Join Broadcast Input' }}
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showPaneMenu = false; gridStore.duplicatePane(pane.id)"
            >
              <CodeBracketIcon class="h-3.5 w-3.5 text-muted-foreground" />
              Duplicate Pane
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showPaneMenu = false; gridStore.activePreview ? gridStore.closePreview() : gridStore.openPreview({ kind: 'web', title: 'Web Preview', url: detectedPorts[0] ? `http://127.0.0.1:${detectedPorts[0]}` : windowLocationOrigin() }, activeDeskId)"
            >
              <ArrowsPointingOutIcon class="h-3.5 w-3.5 text-primary" />
              {{ gridStore.activePreview ? 'Close Web Preview' : 'Open Web Preview' }}
            </button>
          </div>
        </div>

        <!-- Lock / Pin Pane -->
        <button
          v-if="pane.locked"
          type="button"
          @click.stop="gridStore.toggleLockPane(pane.id)"
          title="Pane is locked (click to unlock)"
          class="px-1 py-0.5 rounded text-[9px] font-medium bg-amber-500/15 text-amber-500 border border-amber-500/30 hover:bg-amber-500/25"
        >
          PIN
        </button>

        <!-- Close Pane -->
        <Button
          variant="ghost"
          size="icon"
          :disabled="Boolean(pane.locked)"
          @click.stop="gridStore.closePane(pane.id)"
          :title="pane.locked ? 'Pane is locked — unlock to close' : 'Close pane (Alt+W)'"
          class="h-5 w-5 text-muted-foreground hover:text-destructive disabled:opacity-35"
        >
          <XMarkIcon class="w-3 h-3" />
        </Button>
      </div>
    </div>

    <!-- Terminal + Inline Preview Split -->
    <div class="flex-1 flex min-h-0 w-full overflow-hidden">
      <!-- Terminal Container -->
      <div
        class="flex-1 w-full h-full min-h-0 min-w-0 relative"
        @dragover.prevent="isDragOver = true"
        @dragleave.self="isDragOver = false"
        @drop.prevent="handleFileDrop"
      >
      <PaneBlocksView
        v-if="showBlocksView"
        :blocks="commandBlocks"
        :deskId="activeDeskId"
        :sessionId="pane.sessionId"
        @close="showBlocksView = false; handleFocus()"
        @rerun="handleRerunBlock"
        @clear="commandBlocks = []"
      />
      <div
        v-if="isDragOver || uploadingFile"
        class="pointer-events-none absolute inset-2 z-20 flex items-center justify-center rounded-lg border-2 border-dashed border-primary bg-background/80 backdrop-blur-xs"
      >
        <span class="text-xs font-medium text-primary">
          {{ uploadingFile ? `Uploading to ${deskStore.deskLabel(activeDeskId)}…` : `Drop file to upload to ${deskStore.deskLabel(activeDeskId)}` }}
        </span>
      </div>
      <div
        v-if="isStarting"
        class="pointer-events-none absolute inset-0 z-10 flex items-center justify-center"
      >
        <div class="flex items-center gap-2 rounded-md border border-border/60 bg-card/80 px-3 py-1.5 text-xs text-muted-foreground backdrop-blur-sm">
          <span class="h-3.5 w-3.5 animate-spin rounded-full border-2 border-primary/30 border-t-primary"></span>
          <span>{{ settingsStore.isAgentCommand(pane.shell) ? `Starting ${settingsStore.agentLabelForCommand(pane.shell)}…` : 'Starting shell…' }}</span>
        </div>
      </div>
      <div
        ref="terminalEl"
        class="absolute inset-0 w-full h-full"
        @pointerdown.capture="handleFocus"
        @focusin="gridStore.setFocused(pane.id)"
      ></div>

      <!-- Secret Detected -> Save to Vault Pill -->
      <div
        v-if="detectedSecret"
        class="absolute top-2 right-2.5 z-20 flex flex-wrap items-center gap-1.5 rounded-lg border border-primary/40 bg-card/95 px-2.5 py-1 text-[11px] shadow-lg backdrop-blur-sm max-w-[92%]"
        @pointerdown.prevent.stop
        @click.stop
      >
        <span class="font-mono font-medium text-foreground">{{ detectedSecret.key }}</span>
        <span class="font-mono text-[10px] text-muted-foreground">({{ detectedSecret.maskedPreview }})</span>
        <span v-if="vaultSaveStatus" class="text-emerald-500 font-medium">{{ vaultSaveStatus }}</span>
        <button
          v-else
          type="button"
          @click.stop="saveDetectedSecretToVault"
          class="px-2 py-0.5 rounded bg-primary text-primary-foreground text-[10px] font-medium hover:opacity-90"
        >
          Save to Vault
        </button>
        <button
          type="button"
          @click.stop="detectedSecret = null; vaultSaveStatus = ''"
          title="Dismiss"
          class="px-1 text-muted-foreground hover:text-foreground"
        >
          ×
        </button>
      </div>

      <!-- Floating Quick-Reply Chips on Agent Prompts -->
      <div
        v-if="quickReplies.length > 0"
        class="absolute bottom-2.5 right-2.5 z-20 flex flex-wrap items-center gap-1 rounded-lg border border-amber-500/40 bg-card/95 px-2 py-1 shadow-lg backdrop-blur-sm max-w-[92%]"
        @pointerdown.prevent.stop
        @click.stop
      >
        <span class="text-[10px] font-medium text-amber-500 mr-0.5">Reply:</span>
        <button
          v-for="opt in quickReplies"
          :key="opt.label"
          type="button"
          @click.stop="sendQuickReply(opt.seq)"
          class="px-2 py-0.5 rounded text-[11px] font-mono border transition-colors"
          :class="
            opt.variant === 'primary'
              ? 'border-primary/50 bg-primary/15 text-primary hover:bg-primary/25 font-medium'
              : opt.variant === 'danger'
                ? 'border-destructive/40 bg-destructive/10 text-destructive hover:bg-destructive/20'
                : 'border-border bg-background text-foreground hover:bg-muted'
          "
        >
          {{ opt.label }}
        </button>
        <button
          type="button"
          @click.stop="quickRepliesDismissed = true"
          title="Dismiss quick replies"
          class="ml-0.5 px-1 text-[11px] text-muted-foreground hover:text-foreground"
        >
          ×
        </button>
      </div>
    </div>
    </div>

    <!-- Slim Combined Pane Footer -->
    <div v-if="!isFooterCollapsed" class="h-6 shrink-0 border-t border-border bg-muted/60 px-2 flex items-center justify-between gap-1.5 text-[10px] overflow-hidden">
      <div class="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto no-scrollbar">
        <Badge v-if="settingsStore.isAgentCommand(pane.shell)" variant="outline" class="h-4 shrink-0 border-primary/40 bg-primary/10 px-1.5 text-[9px] text-primary">
          {{ settingsStore.agentLabelForCommand(pane.shell) }}
        </Badge>
        <span v-else class="shrink-0 rounded-full border border-border/70 bg-muted/50 px-1.5 py-0.5 text-[9px] leading-none text-muted-foreground font-medium">
          Shell
        </span>

        <button
          type="button"
          class="inline-flex h-4 shrink-0 max-w-[110px] items-center rounded-full border border-border/70 bg-muted/50 px-1.5 text-[9px] leading-none text-muted-foreground font-mono hover:border-primary/40 hover:bg-primary/5 hover:text-foreground transition-colors"
          :title="`Change working directory: ${pane.cwd}`"
          @click.stop="openFolderPicker"
        >
          <FolderOpenIcon class="mr-1 h-2.5 w-2.5 shrink-0" />
          <span class="truncate">{{ pane.cwd }}</span>
        </button>

        <!-- Combined Actions Menu (Editor, Diff, Handoff) -->
        <div ref="continueMenuRoot" class="relative shrink-0">
          <button
            type="button"
            @click.stop="toggleContinueMenu"
            @keydown.esc.stop="showContinueMenu = false"
            title="Pane Actions: Editor, Git Diff, or Agent Handoff"
            :aria-expanded="showContinueMenu"
            class="inline-flex h-4 items-center gap-1 rounded-full border border-border/70 bg-muted/50 px-1.5 text-[9px] leading-none text-muted-foreground hover:border-primary/40 hover:bg-primary/5 hover:text-foreground transition-colors"
          >
            <span>Actions</span>
            <ChevronUpIcon class="h-2.5 w-2.5 shrink-0" />
          </button>

          <Teleport to="body">
            <div
              v-if="showContinueMenu"
              ref="continueMenuPopup"
              :style="continueMenuStyle"
              class="fixed z-50 min-w-44 rounded-md border border-border bg-card p-1 shadow-lg"
              @pointerdown.stop
              @click.stop
            >
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showContinueMenu = false; editorInitialFile = undefined; editorInitialLine = undefined; showCodeEditorModal = true"
            >
              <CodeBracketIcon class="h-3.5 w-3.5 text-muted-foreground" />
              <span>Open Code Editor</span>
            </button>
            <button
              type="button"
              class="flex w-full items-center gap-2 rounded px-2 py-1 text-left text-[11px] text-foreground hover:bg-muted"
              @click="showContinueMenu = false; showDiffModal = true"
            >
              <CodeBracketIcon class="h-3.5 w-3.5 text-muted-foreground" />
              <span>Git Diff &amp; Hunks</span>
            </button>
            <div class="my-0.5 border-t border-border/60" />
            <div class="px-2 py-1 text-[9px] font-medium text-muted-foreground">
              NioAI Bridge handoff
            </div>
            <button
              v-for="opt in continueAgentOptions"
              :key="opt.id"
              type="button"
              class="flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left text-[11px] text-foreground hover:bg-muted"
              @click="continueToAgent(opt.command)"
            >
              <span class="truncate">{{ opt.label }}</span>
            </button>
            <button
              type="button"
              class="flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left text-[11px] font-medium text-primary hover:bg-muted"
              @click="openHandoffModal()"
            >
              <span class="truncate">Handoff to Pane / Queue...</span>
            </button>
            </div>
          </Teleport>
        </div>

        <span
          v-for="p in detectedPorts"
          :key="`port-${p}`"
          class="inline-flex h-4 shrink-0 items-center rounded-full border overflow-hidden text-[9px] font-mono leading-none"
          :class="tunnelStore.findForward(activeDeskId, p) ? 'border-emerald-500/50 bg-emerald-500/10 text-emerald-500' : 'border-primary/40 bg-primary/10 text-primary'"
        >
          <button
            type="button"
            @click.stop="openOrTunnelPort(p)"
            :title="activeDeskId === 'local' ? `Open http://127.0.0.1:${p}` : tunnelStore.findForward(activeDeskId, p) ? `Open forwarded :${tunnelStore.findForward(activeDeskId, p)?.local_port} -> :${p}` : `1-click tunnel :${p} from ${deskStore.deskLabel(activeDeskId)}`"
            class="px-1.5 h-full hover:bg-primary/20 transition-colors"
          >
            :{{ p }} ↗
          </button>
          <button
            type="button"
            @click.stop="openInlinePortPreview(p)"
            :title="`Preview :${p} inline beside terminal`"
            class="px-1 h-full border-l border-current/25 hover:bg-primary/20 transition-colors"
          >
            👁
          </button>
        </span>

        <div ref="deskMenuRoot" class="relative shrink-0">
          <button
            type="button"
            @click.stop="toggleDeskMenu"
            @keydown.esc.stop="showDeskMenu = false"
            title="Switch machine / Desk for this pane"
            :aria-expanded="showDeskMenu"
            class="inline-flex h-4 items-center gap-1 rounded-full border border-border/70 bg-muted/50 px-1.5 text-[9px] leading-none text-muted-foreground hover:border-primary/40 hover:bg-primary/5 hover:text-foreground transition-colors"
          >
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="ws.isConnected(activeDeskId).value ? 'bg-emerald-500' : 'bg-amber-500'"
            ></span>
            <span>{{ deskStore.deskLabel(activeDeskId) }}</span>
            <span
              v-if="ws.latencyMs(activeDeskId).value !== null"
              class="font-mono tabular-nums"
              :class="(ws.latencyMs(activeDeskId).value ?? 0) < 60 ? 'text-emerald-500' : (ws.latencyMs(activeDeskId).value ?? 0) < 180 ? 'text-amber-500' : 'text-rose-500'"
            >
              {{ ws.latencyMs(activeDeskId).value }}ms
            </span>
            <ChevronUpIcon class="h-2.5 w-2.5 shrink-0" />
          </button>

          <Teleport to="body">
            <div
              v-if="showDeskMenu"
              ref="deskMenuPopup"
              :style="deskMenuStyle"
              class="fixed z-50 min-w-40 rounded-md border border-border bg-card p-1 shadow-lg"
              @pointerdown.stop
              @click.stop
            >
            <div class="px-2 py-1 text-[9px] font-medium text-muted-foreground border-b border-border/60 mb-0.5">
              Switch Desk (Machine)
            </div>
            <button
              v-for="d in deskStore.desks"
              :key="d.id"
              type="button"
              class="flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left text-[11px] hover:bg-muted"
              :class="activeDeskId === d.id ? 'bg-primary/10 text-primary font-medium' : 'text-foreground'"
              @click="switchToDesk(d.id)"
            >
              <span class="flex items-center gap-1.5 truncate">
                <span
                  class="h-1.5 w-1.5 rounded-full shrink-0"
                  :class="ws.isConnected(d.id).value ? 'bg-emerald-500' : 'bg-muted-foreground/50'"
                ></span>
                <span class="truncate">{{ d.name }}</span>
              </span>
              <span v-if="activeDeskId === d.id" class="text-[10px]">✓</span>
            </button>
            </div>
          </Teleport>
        </div>
      </div>
      <Button
        variant="ghost"
        size="icon"
        class="h-4 w-4 shrink-0 text-muted-foreground hover:text-foreground"
        title="Collapse pane footer"
        @click.stop="isFooterCollapsed = true"
      >
        <ChevronDownIcon class="h-3 w-3" />
      </Button>
    </div>
    <div v-else class="h-4 shrink-0 flex items-center justify-end border-t border-border/70 bg-muted/50 px-1">
      <Button
        variant="ghost"
        size="icon"
        class="h-4 w-4 text-muted-foreground hover:text-foreground"
        title="Expand pane footer"
        @click.stop="isFooterCollapsed = false"
      >
        <ChevronUpIcon class="h-3 w-3" />
      </Button>
    </div>

    <AppModal v-if="showCwdModal" title="Change folder" description="Choose the working folder for this pane." @close="showCwdModal = false">
      <template #icon><FolderOpenIcon class="w-4 h-4" /></template>
      <div class="space-y-4">
          <div class="space-y-3">
            <div class="flex items-center gap-2">
              <input
                v-model="cwdInput"
                @keydown.enter.prevent="fetchDirs(cwdInput)"
                type="text"
                class="min-w-0 flex-1 h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 font-mono"
                aria-label="Working folder"
                placeholder="/path/to/folder"
              />
              <Button variant="outline" size="sm" class="h-9" @click="fetchDirs(cwdInput)">Go</Button>
            </div>
            <input
              v-model="cwdFilter"
              type="text"
              class="w-full h-9 px-3 rounded-md border border-border bg-muted/30 text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15"
              aria-label="Search folders"
              placeholder="Search"
              autofocus
            />
          </div>
          <div class="h-48 overflow-y-auto rounded-lg border border-border bg-muted/20 relative">
            <div v-if="cwdLoading" class="absolute inset-0 flex items-center justify-center bg-background/50">
              <span class="text-xs text-muted-foreground">Loading...</span>
            </div>
            <ul v-else-if="filteredDirs.length" class="py-1">
              <li 
                v-for="d in filteredDirs" 
                :key="d"
                @click="selectDir(d)"
                class="px-4 py-1.5 text-xs text-foreground hover:bg-secondary cursor-pointer flex items-center gap-2"
              >
                <FolderOpenIcon class="w-3.5 h-3.5 text-muted-foreground" />
                <span :class="{'font-medium text-primary': d === '..'}">{{ d }}</span>
              </li>
            </ul>
            <div v-else class="p-4 text-center text-xs text-muted-foreground">
              No folders found
            </div>
          </div>
      </div>
      <template #footer>
        <Button variant="ghost" size="sm" @click="showCwdModal = false">Cancel</Button>
        <Button variant="default" size="sm" @click="changeWorkingDirectory">Restart pane here</Button>
      </template>
    </AppModal>

    <CodeEditorModal
      v-if="showCodeEditorModal"
      :initial-dir="pane.cwd || '~'"
      :desk-id="activeDeskId"
      :initial-file="editorInitialFile"
      :initial-line="editorInitialLine"
      @close="showCodeEditorModal = false; editorInitialFile = undefined; editorInitialLine = undefined"
    />

    <AppModal
      v-if="showShareModal"
      title="Share Live Pane"
      description="Create a scoped, expiring link for pair debugging (no full Desk token exposed)."
      @close="showShareModal = false"
    >
      <div class="space-y-4">
        <div class="flex flex-wrap items-center gap-3">
          <label class="flex items-center gap-2 text-xs text-foreground cursor-pointer">
            <input type="radio" :value="true" v-model="shareReadOnly" class="accent-primary" />
            <span>View-Only</span>
          </label>
          <label class="flex items-center gap-2 text-xs text-foreground cursor-pointer">
            <input type="radio" :value="false" v-model="shareReadOnly" class="accent-primary" />
            <span>Co-Pilot (Interactive)</span>
          </label>
          <select
            v-model="shareTtlMinutes"
            class="ml-auto px-2.5 py-1 rounded-md border border-border bg-background text-xs text-foreground outline-none"
          >
            <option :value="15">15 minutes</option>
            <option :value="60">1 hour</option>
            <option :value="1440">24 hours</option>
          </select>
        </div>

        <Button variant="default" size="sm" @click="createShareLink">
          Generate &amp; Copy Share Link
        </Button>

        <div v-if="shareStatusMsg" class="text-[11px] text-primary">{{ shareStatusMsg }}</div>

        <div v-if="activeShares.length > 0" class="space-y-2 pt-2 border-t border-border/60">
          <p class="text-[11px] font-medium text-muted-foreground">Active Share Links</p>
          <div
            v-for="s in activeShares"
            :key="s.share_id"
            class="flex items-center justify-between gap-2 rounded-md border border-border/60 bg-muted/30 px-2.5 py-1.5 text-[11px]"
          >
            <span class="font-mono truncate">{{ s.share_id }}</span>
            <Badge variant="outline" class="text-[10px]">{{ s.read_only ? 'View-Only' : 'Co-Pilot' }}</Badge>
            <div class="flex items-center gap-1 shrink-0">
              <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="copyShareUrl(s)">Copy</Button>
              <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive" @click="revokeShareLink(s.share_id)">Revoke</Button>
            </div>
          </div>
        </div>
      </div>
      <template #footer>
        <Button variant="default" size="sm" @click="showShareModal = false">Done</Button>
      </template>
    </AppModal>

    <DiffReviewModal
      v-if="showDiffModal"
      :cwd="pane.cwd || '~'"
      :desk-id="activeDeskId"
      @close="showDiffModal = false"
      @openEditor="(p, line) => { showDiffModal = false; editorInitialFile = p; editorInitialLine = line; showCodeEditorModal = true }"
    />

    <AppModal
      v-if="pendingGuardrail"
      title="Command Safety Shield"
      :subtitle="`${deskStore.deskLabel(activeDeskId)} (${activeDeskRole.toUpperCase()})`"
      maxWidthClass="max-w-md"
      @close="cancelGuardedExecution"
    >
      <div class="space-y-3 text-xs">
        <div class="flex items-center gap-2">
          <Badge :variant="pendingGuardrail.match.severity === 'critical' ? 'destructive' : 'default'">
            {{ pendingGuardrail.match.severity.toUpperCase() }}
          </Badge>
          <span class="font-semibold text-foreground">{{ pendingGuardrail.match.title }}</span>
        </div>
        <p class="text-muted-foreground">{{ pendingGuardrail.match.reason }}</p>
        <pre class="rounded border border-destructive/40 bg-destructive/10 p-2 font-mono text-[11px] text-foreground whitespace-pre-wrap">{{ pendingGuardrail.match.command }}</pre>
      </div>
      <template #footer>
        <Button variant="ghost" size="sm" @click="cancelGuardedExecution">Cancel &amp; Clear</Button>
        <Button variant="destructive" size="sm" @click="confirmGuardedExecution">Execute Anyway</Button>
      </template>
    </AppModal>
  </div>
</template>
