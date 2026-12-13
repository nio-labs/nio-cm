import { defineStore } from 'pinia'
import { computed, ref, watch } from 'vue'
import {
  getTerminalTheme,
  isTerminalThemeDark,
  TERMINAL_THEMES,
  type XtermTheme,
} from '../composables/terminalThemes'

export interface AgentOption {
  id: string
  label: string
  shortLabel: string
  command: string
}

export type DeskOs = 'windows' | 'macos' | 'linux'

export interface ShellOption {
  value: string
  label: string
}

export const SHELL_OPTIONS_BY_OS: Record<DeskOs, ShellOption[]> = {
  windows: [
    { value: 'bash', label: 'Git Bash (Default)' },
    { value: 'powershell.exe', label: 'Windows PowerShell' },
    { value: 'pwsh.exe', label: 'PowerShell 7 (pwsh)' },
    { value: 'cmd.exe', label: 'Command Prompt (cmd)' },
  ],
  macos: [
    { value: '/bin/zsh', label: 'Zsh (Default)' },
    { value: '/bin/bash', label: 'Bash' },
    { value: 'fish', label: 'Fish' },
    { value: '/bin/sh', label: 'POSIX sh' },
  ],
  linux: [
    { value: '/bin/bash', label: 'Bash (Default)' },
    { value: 'zsh', label: 'Zsh' },
    { value: 'fish', label: 'Fish' },
    { value: '/bin/sh', label: 'POSIX sh' },
  ],
}

export function normalizeDeskOs(raw?: string): DeskOs {
  const lower = (raw || '').toLowerCase()
  if (lower.includes('win')) return 'windows'
  if (lower.includes('mac') || lower.includes('darwin')) return 'macos'
  if (lower.includes('linux')) return 'linux'
  const nav = typeof navigator !== 'undefined' ? navigator.userAgent.toLowerCase() : ''
  if (nav.includes('win')) return 'windows'
  if (nav.includes('mac')) return 'macos'
  return 'linux'
}

export const DEFAULT_SHELL_BY_OS: Record<DeskOs, string> = {
  windows: 'bash',
  macos: '/bin/zsh',
  linux: '/bin/bash',
}

export const AGENT_OPTIONS: AgentOption[] = [
  { id: 'nio', label: 'NioAI (Default)', shortLabel: 'NioAI', command: 'nio' },
  { id: 'agy', label: 'AGY (Antigravity)', shortLabel: 'AGY', command: 'agy' },
  { id: 'codex', label: 'Codex CLI', shortLabel: 'Codex', command: 'codex' },
  { id: 'claude', label: 'Claude Code', shortLabel: 'Claude', command: 'claude' },
  { id: 'cline', label: 'Cline', shortLabel: 'Cline', command: 'cline' },
  { id: 'opencode', label: 'OpenCode', shortLabel: 'OpenCode', command: 'opencode' },
  { id: 'kilo', label: 'Kilo', shortLabel: 'Kilo', command: 'kilo' },
  { id: 'custom', label: 'Custom command…', shortLabel: 'Agent', command: '' },
]

export interface FontFamilyOption {
  value: string
  label: string
}

export const FONT_FAMILIES: FontFamilyOption[] = [
  {
    value:
      "'Google Sans Code', 'JetBrains Mono', 'Fira Code', 'Source Code Pro', 'Roboto Mono', 'Space Mono', monospace",
    label: 'Google Sans Code (Default)',
  },
  {
    value: "'JetBrains Mono', 'Fira Code', 'Source Code Pro', monospace",
    label: 'JetBrains Mono',
  },
  { value: "'Fira Code', monospace", label: 'Fira Code' },
  { value: "'Source Code Pro', monospace", label: 'Source Code Pro' },
  { value: "'Roboto Mono', monospace", label: 'Roboto Mono' },
  { value: "'Space Mono', monospace", label: 'Space Mono' },
  { value: "'IBM Plex Mono', monospace", label: 'IBM Plex Mono' },
  { value: "'Ubuntu Mono', monospace", label: 'Ubuntu Mono' },
  { value: "'Inconsolata', monospace", label: 'Inconsolata' },
]

export const DEFAULT_FONT = FONT_FAMILIES[0].value

export const useSettingsStore = defineStore('settings', () => {
  const defaultAgent = ref<string>('nio')
  const customAgentCommand = ref<string>('')
  const defaultShellByOs = ref<Record<DeskOs, string>>({ ...DEFAULT_SHELL_BY_OS })
  const terminalTheme = ref<string>('aurora-light')
  const fontFamily = ref<string>(DEFAULT_FONT)
  const terminalFontSize = ref<number>(12)
  const cursorStyle = ref<'block' | 'underline' | 'bar'>('bar')
  const cursorBlink = ref<boolean>(true)
  const copyOnSelect = ref<boolean>(true)
  const uiScale = ref<number>(1)
  const syncDeskMemory = ref<boolean>(false)

  const saved = localStorage.getItem('niocm_settings')
  if (saved) {
    try {
      const parsed = JSON.parse(saved)
      if (parsed.defaultAgent) {
        defaultAgent.value = parsed.defaultAgent
      }
      if (typeof parsed.customAgentCommand === 'string') {
        customAgentCommand.value = parsed.customAgentCommand
      }
      if (parsed.defaultShellByOs && typeof parsed.defaultShellByOs === 'object') {
        defaultShellByOs.value = {
          ...DEFAULT_SHELL_BY_OS,
          ...parsed.defaultShellByOs,
        }
      }
      if (parsed.terminalTheme && parsed.terminalTheme !== 'match-ui') {
        terminalTheme.value = parsed.terminalTheme
      }
      if (parsed.fontFamily) {
        fontFamily.value = parsed.fontFamily
      }
      if (parsed.terminalFontSize) {
        terminalFontSize.value = parsed.terminalFontSize
      }
      if (parsed.cursorStyle) {
        cursorStyle.value = parsed.cursorStyle
      }
      if (typeof parsed.cursorBlink === 'boolean') {
        cursorBlink.value = parsed.cursorBlink
      }
      if (typeof parsed.copyOnSelect === 'boolean') {
        copyOnSelect.value = parsed.copyOnSelect
      }
      if (parsed.uiScale) {
        uiScale.value = parsed.uiScale
      }
      if (typeof parsed.syncDeskMemory === 'boolean') {
        syncDeskMemory.value = parsed.syncDeskMemory
      }
    } catch (_) {}
  }

  function hexToHsl(hex: string): string {
    let r = 0, g = 0, b = 0
    if (hex.length === 4) {
      r = parseInt(hex[1] + hex[1], 16)
      g = parseInt(hex[2] + hex[2], 16)
      b = parseInt(hex[3] + hex[3], 16)
    } else if (hex.length === 7) {
      r = parseInt(hex.substring(1, 3), 16)
      g = parseInt(hex.substring(3, 5), 16)
      b = parseInt(hex.substring(5, 7), 16)
    }
    r /= 255
    g /= 255
    b /= 255
    const max = Math.max(r, g, b), min = Math.min(r, g, b)
    let h = 0, s = 0, l = (max + min) / 2
    if (max !== min) {
      const d = max - min
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min)
      switch (max) {
        case r: h = (g - b) / d + (g < b ? 6 : 0); break
        case g: h = (b - r) / d + 2; break
        case b: h = (r - g) / d + 4; break
      }
      h /= 6
    }
    return `${Math.round(h * 360)} ${Math.round(s * 100)}% ${Math.round(l * 100)}%`
  }

const THEME_ACCENTS: Record<string, string> = {
  'github-dark': '#1f6feb',
  'github-light': '#0550ae',
  'one-dark': '#61afef',
  'one-light': '#4078f2',
  'ember': '#c47f52',
  'dracula': '#ff79c6',
  'tokyo-night': '#7aa2f7',
  'night-owl': '#82aaff',
  'ayu-dark': '#e6b450',
  'gruvbox-dark': '#fe8019',
  'deep-night': '#58a6ff',
  'catppuccin': '#cba6f7',
  'solarized-dark': '#268bd2',
  'solarized-light': '#1f6feb',
  'claw': '#d44d44',
  'midnight': '#4c8dff',
  'nord': '#5e81ac',
  'nord-light': '#1d55c0',
  'codex-dark': '#1f6feb',
  'codex': '#008080',
  'cyberpunk': '#c9b400',
  'cyberpunk-light': '#b89400',
  'msdos': '#00aa00',
  'aurora': '#10b981',
  'aurora-light': '#008080',
  'candy': '#a78bfa',
  'slate': '#404040',
  'phosphor': '#1fd44f',
  'amber': '#ff9f00',
  'cream': '#8b5a2b',
  'ocean-breeze': '#4a90a4',
  'lavender-dream': '#9b72cf',
  'mint-fresh': '#5cb85c',
}

  function applyAppTheme() {
    if (isTerminalThemeDark(terminalTheme.value)) {
      document.documentElement.classList.add('dark')
    } else {
      document.documentElement.classList.remove('dark')
    }
    
    const palette = getTerminalTheme(terminalTheme.value)
    document.querySelector('meta[name="theme-color"]')?.setAttribute('content', palette.background)
    const bgHsl = hexToHsl(palette.background)
    const fgHsl = hexToHsl(palette.foreground)
    
    document.documentElement.style.setProperty('--background', bgHsl)
    document.documentElement.style.setProperty('--card', bgHsl)
    document.documentElement.style.setProperty('--card-foreground', fgHsl)
    document.documentElement.style.setProperty('--popover', bgHsl)
    document.documentElement.style.setProperty('--popover-foreground', fgHsl)
    document.documentElement.style.setProperty('--foreground', fgHsl)
    
    // Sync Primary accent with Terminal Theme
    const accentHex = THEME_ACCENTS[terminalTheme.value] || palette.cursor || '#008080'
    const primaryHsl = hexToHsl(accentHex)
    document.documentElement.style.setProperty('--primary', primaryHsl)
    document.documentElement.style.setProperty('--ring', primaryHsl)
  }

  function applyFontFamily() {
    document.documentElement.style.setProperty('--app-font-family', fontFamily.value)
  }

  function saveSettings() {
    localStorage.setItem(
      'niocm_settings',
      JSON.stringify({
        defaultAgent: defaultAgent.value,
        customAgentCommand: customAgentCommand.value,
        defaultShellByOs: defaultShellByOs.value,
        terminalTheme: terminalTheme.value,
        fontFamily: fontFamily.value,
        terminalFontSize: terminalFontSize.value,
        cursorStyle: cursorStyle.value,
        cursorBlink: cursorBlink.value,
        copyOnSelect: copyOnSelect.value,
        uiScale: uiScale.value,
        syncDeskMemory: syncDeskMemory.value,
      })
    )
    applyAppTheme()
    applyFontFamily()
  }

  function setTerminalTheme(name: string) {
    terminalTheme.value = name
    saveSettings()
  }

  function setFontFamily(font: string) {
    fontFamily.value = font
    saveSettings()
  }

  function setTerminalFontSize(size: number) {
    terminalFontSize.value = size
    saveSettings()
  }

  function setCursorStyle(style: 'block' | 'underline' | 'bar') {
    cursorStyle.value = style
    saveSettings()
  }

  function setCursorBlink(blink: boolean) {
    cursorBlink.value = blink
    saveSettings()
  }

  function setCopyOnSelect(copy: boolean) {
    copyOnSelect.value = copy
    saveSettings()
  }

  function setUiScale(scale: number) {
    uiScale.value = scale
    document.documentElement.style.fontSize = `${16 * scale}px`
    saveSettings()
  }

  function setDefaultAgent(agentId: string) {
    defaultAgent.value = agentId
    saveSettings()
  }

  function setCustomAgentCommand(cmd: string) {
    customAgentCommand.value = cmd
    saveSettings()
  }

  function setDefaultShellForOs(os: DeskOs, shell: string) {
    defaultShellByOs.value = {
      ...defaultShellByOs.value,
      [os]: shell,
    }
    saveSettings()
  }

  function shellCommandForOs(rawOs?: string): string {
    const os = normalizeDeskOs(rawOs)
    return defaultShellByOs.value[os] || DEFAULT_SHELL_BY_OS[os]
  }

  function resetSettings() {
    defaultAgent.value = 'nio'
    customAgentCommand.value = ''
    defaultShellByOs.value = { ...DEFAULT_SHELL_BY_OS }
    terminalTheme.value = 'aurora-light'
    fontFamily.value = DEFAULT_FONT
    terminalFontSize.value = 12
    cursorStyle.value = 'bar'
    cursorBlink.value = true
    copyOnSelect.value = true
    uiScale.value = 1
    syncDeskMemory.value = false
    document.documentElement.style.fontSize = '16px'
    saveSettings()
  }

  function exportConfigJson(): string {
    let desks: unknown = {}
    try {
      desks = JSON.parse(localStorage.getItem('niocm_desks') || '{}')
    } catch (_) {}
    return JSON.stringify(
      {
        version: 1,
        settings: {
          defaultAgent: defaultAgent.value,
          customAgentCommand: customAgentCommand.value,
          defaultShellByOs: defaultShellByOs.value,
          terminalTheme: terminalTheme.value,
          fontFamily: fontFamily.value,
          terminalFontSize: terminalFontSize.value,
          cursorStyle: cursorStyle.value,
          cursorBlink: cursorBlink.value,
          copyOnSelect: copyOnSelect.value,
          uiScale: uiScale.value,
          syncDeskMemory: syncDeskMemory.value,
        },
        desks,
      },
      null,
      2
    )
  }

  function importConfigJson(raw: string): void {
    const parsed = JSON.parse(raw)
    const s = parsed?.settings || parsed
    if (s.defaultAgent) defaultAgent.value = String(s.defaultAgent)
    if (typeof s.customAgentCommand === 'string') customAgentCommand.value = s.customAgentCommand
    if (s.defaultShellByOs && typeof s.defaultShellByOs === 'object') {
      defaultShellByOs.value = { ...DEFAULT_SHELL_BY_OS, ...s.defaultShellByOs }
    }
    if (s.terminalTheme) terminalTheme.value = String(s.terminalTheme)
    if (s.fontFamily) fontFamily.value = String(s.fontFamily)
    if (typeof s.terminalFontSize === 'number') terminalFontSize.value = s.terminalFontSize
    if (s.cursorStyle) cursorStyle.value = s.cursorStyle
    if (typeof s.cursorBlink === 'boolean') cursorBlink.value = s.cursorBlink
    if (typeof s.copyOnSelect === 'boolean') copyOnSelect.value = s.copyOnSelect
    if (typeof s.syncDeskMemory === 'boolean') syncDeskMemory.value = s.syncDeskMemory
    if (typeof s.uiScale === 'number') {
      uiScale.value = s.uiScale
      document.documentElement.style.fontSize = `${16 * s.uiScale}px`
    }
    if (parsed?.desks && typeof parsed.desks === 'object') {
      localStorage.setItem('niocm_desks', JSON.stringify(parsed.desks))
    }
    saveSettings()
  }

  const activeAgentCommand = computed(() => {
    if (defaultAgent.value === 'custom') {
      return customAgentCommand.value.trim() || 'nio'
    }
    return AGENT_OPTIONS.find((a) => a.id === defaultAgent.value)?.command || 'nio'
  })

  const activeAgentLabel = computed(() => {
    if (defaultAgent.value === 'custom') {
      const cmd = customAgentCommand.value.trim()
      return cmd || 'Custom Agent'
    }
    return AGENT_OPTIONS.find((a) => a.id === defaultAgent.value)?.shortLabel || 'NioAI'
  })

  function isAgentCommand(shell?: string): boolean {
    if (!shell) return false
    if (shell === activeAgentCommand.value) return true
    return AGENT_OPTIONS.some((a) => a.command && a.command === shell)
  }

  function agentLabelForCommand(shell?: string): string {
    if (!shell) return 'Agent'
    const matched = AGENT_OPTIONS.find((a) => a.command && a.command === shell)
    if (matched) return matched.shortLabel
    if (shell === activeAgentCommand.value) return activeAgentLabel.value
    return shell
  }

  function getActiveTerminalPalette(): XtermTheme {
    return getTerminalTheme(terminalTheme.value)
  }

  applyAppTheme()
  applyFontFamily()
  document.documentElement.style.fontSize = `${16 * uiScale.value}px`

  return {
    defaultAgent,
    customAgentCommand,
    defaultShellByOs,
    shellOptionsByOs: SHELL_OPTIONS_BY_OS,
    activeAgentCommand,
    activeAgentLabel,
    availableAgents: AGENT_OPTIONS,
    terminalTheme,
    fontFamily,
    terminalFontSize,
    cursorStyle,
    cursorBlink,
    copyOnSelect,
    uiScale,
    syncDeskMemory,
    terminalFont: fontFamily, // Terminal synchronizes with the chosen font
    availableTerminalThemes: TERMINAL_THEMES,
    availableFontFamilies: FONT_FAMILIES,
    setTerminalTheme,
    setFontFamily,
    setTerminalFontSize,
    setCursorStyle,
    setCursorBlink,
    setCopyOnSelect,
    setUiScale,
    setSyncDeskMemory: (val: boolean) => {
      syncDeskMemory.value = val
      saveSettings()
    },
    setDefaultAgent,
    setCustomAgentCommand,
    setDefaultShellForOs,
    shellCommandForOs,
    resetSettings,
    exportConfigJson,
    importConfigJson,
    isAgentCommand,
    agentLabelForCommand,
    getActiveTerminalPalette,
  }
})
