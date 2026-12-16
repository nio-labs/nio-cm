export type PaneStatus = 'idle' | 'running' | 'agent' | 'waiting_approval'

export interface AgentMetadata {
  model?: string
  mode?: 'ask' | 'plan' | 'build'
  persona?: string
  lastAction?: string
}

export type DeskTransport = 'local' | 'lan' | 'tailscale' | 'cloudflared' | 'railway'
export type DeskRole = 'local' | 'dev' | 'staging' | 'prod' | 'sandbox'

export interface DeskTelemetry {
  cpu_percent: number
  mem_used_mb: number
  mem_total_mb: number
  disk_free_gb: number
  disk_total_gb: number
}

export interface Desk {
  id: string
  name: string
  alias?: string
  url: string
  relayUrl?: string
  token?: string
  transport: DeskTransport
  role?: DeskRole
  isLocal?: boolean
  hostname?: string
  machine_type?: string
  os?: string
  arch?: string
  cpu_cores?: number
  version?: string
  auth_required?: boolean
  available_agents?: string[]
  telemetry?: DeskTelemetry
}

export interface TailscalePeerInfo {
  id: string
  hostname: string
  dns_name: string
  ip: string
  os: string
  online: boolean
  ws_url: string
}

export interface AppStreamMeta {
  deskId: string
  windowId: string
  appName: string
  title: string
  viewOnly?: boolean
}

export interface TerminalPane {
  id: string
  kind?: 'terminal' | 'app-stream'
  appStream?: AppStreamMeta
  deskId?: string // Defaults to 'local'
  sessionId: string // ID matched with backend PTY session
  sequenceId: number
  title: string
  shell: string // "nio", "bash", "zsh", "sh"
  args?: string[]
  env?: Record<string, string>
  cwd?: string
  status: PaneStatus
  locked?: boolean
  agentMetadata?: AgentMetadata
  createdAt: number
}

export interface WorkspaceSession {
  id: string
  name: string
  cwd: string
  panes: TerminalPane[]
  activePaneId: string | null
  createdAt: number
}

export interface WsRequest {
  id: number
  command: string
  args?: Record<string, any>
}

export interface WsReply {
  id: number
  ok: boolean
  result?: any
  error?: string
}

export interface WsEvent {
  event: string
  payload: any
}
