<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useQueueStore } from '../../stores/queueStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { RefreshIcon } from '@hugeicons/core-free-icons'

type AssembleRole = 'planning' | 'developing' | 'verifying' | 'auditing'

interface AgentReadiness {
  id: string
  label: string
  command: string
  installed: boolean
  ready: boolean
  status: 'ready' | 'needs_auth' | 'not_installed'
  auth_hint: string
  install_hint: string
  login_command: string
}

interface StageForm {
  role: AssembleRole
  title: string
  required: boolean
  enabled: boolean
  agent: string
  deskId: string
  model: string
  extraFlags: string
  useWorktree: boolean
  useGpuHub: boolean
}

interface AssembleStageState {
  config: {
    role: AssembleRole
    enabled: boolean
    agent: string
    desk_id: string
  }
  status: string
  prompt: string
  handoff_id: string
  output: string
}

interface AssembleRun {
  id: string
  goal: string
  cwd: string
  status: string
  stages: AssembleStageState[]
  created_at_ms: number
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const queueStore = useQueueStore()
const ws = useWebSocket()

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
)

const goal = ref('')
const cwd = ref(focusedPane.value?.cwd || '~')

const stages = ref<StageForm[]>([
  {
    role: 'planning',
    title: 'Planning',
    required: false,
    enabled: true,
    agent: 'claude',
    deskId: 'local',
    model: '',
    extraFlags: '',
    useWorktree: false,
    useGpuHub: false,
  },
  {
    role: 'developing',
    title: 'Developing',
    required: true,
    enabled: true,
    agent: 'codex',
    deskId: 'local',
    model: '',
    extraFlags: '',
    useWorktree: true,
    useGpuHub: false,
  },
  {
    role: 'verifying',
    title: 'Verifying',
    required: false,
    enabled: true,
    agent: 'nio',
    deskId: 'local',
    model: '',
    extraFlags: '',
    useWorktree: false,
    useGpuHub: false,
  },
  {
    role: 'auditing',
    title: 'Auditing',
    required: false,
    enabled: false,
    agent: 'claude',
    deskId: 'local',
    model: '',
    extraFlags: '',
    useWorktree: false,
    useGpuHub: false,
  },
])

const readinessByDesk = ref<Record<string, AgentReadiness[]>>({})
const probing = ref(false)
const launching = ref(false)
const runs = ref<AssembleRun[]>([])
const activeRun = ref<AssembleRun | null>(null)
const errorMsg = ref('')
const statusMsg = ref('')

const AGENT_CHOICES = [
  { id: 'nio', label: 'NioAI (nio)' },
  { id: 'claude', label: 'Claude Code (claude)' },
  { id: 'codex', label: 'Codex CLI (codex)' },
  { id: 'gemini', label: 'Gemini CLI (gemini)' },
  { id: 'opencode', label: 'OpenCode (opencode)' },
  { id: 'aider', label: 'Aider (aider)' },
]

async function probeDesks() {
  probing.value = true
  try {
    const deskIds = Array.from(new Set(stages.value.map((s) => s.deskId)))
    for (const dId of deskIds) {
      try {
        const res = await fetch(deskStore.deskHttpUrl(dId, '/api/agents/status'))
        const data = await res.json()
        if (data?.ok && Array.isArray(data.agents)) {
          readinessByDesk.value[dId] = data.agents
        }
      } catch {}
    }
  } finally {
    probing.value = false
  }
}

async function loadRuns() {
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/assemble/runs'))
    const data = await res.json()
    if (data?.ok && Array.isArray(data.runs)) {
      runs.value = data.runs
      if (!activeRun.value && runs.value.length > 0) {
        activeRun.value = runs.value[0]
      }
    }
  } catch {}
}

onMounted(() => {
  void probeDesks()
  void loadRuns()
})

function agentProbeFor(deskId: string, agentCmd: string): AgentReadiness | undefined {
  return readinessByDesk.value[deskId]?.find((a) => a.command === agentCmd || a.id === agentCmd)
}

function statusBadgeClass(status?: string): string {
  switch (status) {
    case 'ready':
    case 'completed':
      return 'border-emerald-500/50 bg-emerald-500/10 text-emerald-500'
    case 'needs_auth':
    case 'running':
      return 'border-amber-500/50 bg-amber-500/10 text-amber-500'
    case 'not_installed':
    case 'failed':
      return 'border-destructive/50 bg-destructive/10 text-destructive'
    default:
      return 'border-border text-muted-foreground'
  }
}

function authenticateInPane(stage: StageForm) {
  const probe = agentProbeFor(stage.deskId, stage.agent)
  const loginCmd = probe?.login_command || stage.agent
  const pane = gridStore.addShellPane(`Auth: ${stage.agent}`, cwd.value || '~', stage.deskId)
  if (!pane) {
    errorMsg.value = 'Maximum pane limit reached.'
    return
  }
  setTimeout(() => {
    if (pane.sessionId) {
      ws.sendCommand(
        'pty_write',
        { sessionId: pane.sessionId, data: `${loginCmd}\r` },
        stage.deskId || 'local'
      ).catch(() => {})
    }
  }, 900)
  emit('close')
}

async function launchAssemble() {
  errorMsg.value = ''
  statusMsg.value = ''
  if (!goal.value.trim()) {
    errorMsg.value = 'Enter a goal for Nio Assemble.'
    return
  }

  launching.value = true
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/assemble/runs'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        goal: goal.value.trim(),
        cwd: cwd.value.trim() || '~',
        stages: stages.value.map((s) => ({
          role: s.role,
          enabled: s.required ? true : s.enabled,
          agent: s.agent,
          desk_id: s.deskId,
          model: s.model.trim(),
          extra_flags: s.extraFlags.trim(),
          use_worktree: s.useWorktree,
          use_gpu_hub: s.useGpuHub,
        })),
      }),
    })
    const data = await res.json()
    if (!data?.ok || !data.run) {
      errorMsg.value = data?.error || 'Failed to launch Nio Assemble run.'
      return
    }
    const created: AssembleRun = data.run
    activeRun.value = created
    runs.value.unshift(created)

    // Enqueue enabled stages into Auto-Dispatch Queue in order
    let queuedCount = 0
    for (const st of created.stages) {
      if (st.config.enabled && st.prompt) {
        queueStore.enqueue(st.prompt, st.config.agent)
        queuedCount++
      }
    }
    statusMsg.value = `Launched ${created.id}: queued ${queuedCount} stage(s) for Nio Rhino execution.`
  } catch (e: unknown) {
    errorMsg.value = e instanceof Error ? e.message : String(e)
  } finally {
    launching.value = false
  }
}

async function abortActiveRun() {
  if (!activeRun.value) return
  try {
    const res = await fetch(
      deskStore.deskHttpUrl('local', `/api/assemble/runs/${encodeURIComponent(activeRun.value.id)}/abort`),
      { method: 'POST' }
    )
    const data = await res.json()
    if (data?.ok && data.run) {
      activeRun.value = data.run
      await loadRuns()
    }
  } catch {}
}
</script>

<template>
  <AppModal
    title="Nio Assemble — Multi-Agent Orchestrator"
    description="Assign Planning, Developing, Verifying, and Auditing roles across Desks with pre-flight CLI &amp; auth probes."
    max-width-class="max-w-3xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Goal & Workspace -->
      <div class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-2.5">
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground sm:col-span-2">
            <span>Mission / Goal</span>
            <input
              v-model="goal"
              type="text"
              placeholder="e.g. Implement OAuth login, add unit tests, and audit git diff"
              class="h-8 rounded-md border border-border bg-background px-2.5 text-xs text-foreground"
            />
          </label>
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>Workspace CWD</span>
            <input
              v-model="cwd"
              type="text"
              placeholder="~"
              class="h-8 rounded-md border border-border bg-background px-2.5 text-xs font-mono text-foreground"
            />
          </label>
        </div>

        <div class="flex items-center justify-between pt-0.5">
          <span class="text-[11px] text-muted-foreground">
            Pre-flight probe checks CLI installation &amp; auth on each selected Desk.
          </span>
          <Button variant="ghost" size="sm" @click="probeDesks" :disabled="probing" class="h-7 px-2 text-[11px]">
            <HugeiconsIcon :icon="RefreshIcon" class="w-3.5 h-3.5 mr-1" />
            {{ probing ? 'Probing...' : 'Re-probe Agents' }}
          </Button>
        </div>
      </div>

      <!-- 4 Role Rows -->
      <div class="flex flex-col gap-2">
        <div
          v-for="stage in stages"
          :key="stage.role"
          class="rounded-lg border border-border bg-card p-2.5 flex flex-col gap-2"
          :class="{ 'opacity-60': !stage.required && !stage.enabled }"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <input
                v-if="!stage.required"
                v-model="stage.enabled"
                type="checkbox"
                class="rounded"
              />
              <span class="text-xs font-semibold text-foreground">{{ stage.title }}</span>
              <Badge v-if="stage.required" variant="outline" class="text-[9px]">Required</Badge>
            </div>

            <div class="flex items-center gap-1.5">
              <template v-if="agentProbeFor(stage.deskId, stage.agent)">
                <Badge
                  variant="outline"
                  class="text-[10px]"
                  :class="statusBadgeClass(agentProbeFor(stage.deskId, stage.agent)?.status)"
                  :title="agentProbeFor(stage.deskId, stage.agent)?.installed ? agentProbeFor(stage.deskId, stage.agent)?.auth_hint : agentProbeFor(stage.deskId, stage.agent)?.install_hint"
                >
                  {{
                    agentProbeFor(stage.deskId, stage.agent)?.status === 'ready'
                      ? 'Ready'
                      : agentProbeFor(stage.deskId, stage.agent)?.status === 'needs_auth'
                        ? 'Needs Auth'
                        : 'Not Installed'
                  }}
                </Badge>
                <Button
                  v-if="agentProbeFor(stage.deskId, stage.agent)?.status === 'needs_auth'"
                  variant="outline"
                  size="sm"
                  @click="authenticateInPane(stage)"
                  class="h-6 px-2 text-[10px]"
                >
                  Auth in Pane
                </Button>
              </template>
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <select
              v-model="stage.agent"
              :disabled="!stage.required && !stage.enabled"
              class="h-7 rounded border border-border bg-background px-2 text-[11px] text-foreground"
            >
              <option v-for="ag in AGENT_CHOICES" :key="ag.id" :value="ag.id">
                {{ ag.label }}
              </option>
            </select>

            <select
              v-model="stage.deskId"
              :disabled="!stage.required && !stage.enabled"
              @change="probeDesks()"
              class="h-7 rounded border border-border bg-background px-2 text-[11px] text-foreground"
            >
              <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
                Desk: {{ d.name }}
              </option>
            </select>

            <input
              v-model="stage.model"
              :disabled="!stage.required && !stage.enabled"
              type="text"
              placeholder="Model override (optional)"
              class="h-7 flex-1 min-w-[140px] rounded border border-border bg-background px-2 text-[11px] font-mono text-foreground"
            />

            <label v-if="stage.role === 'developing'" class="flex items-center gap-1 text-[11px] text-muted-foreground cursor-pointer">
              <input v-model="stage.useWorktree" type="checkbox" class="rounded" />
              <span>Worktree</span>
            </label>

            <label class="flex items-center gap-1 text-[11px] text-muted-foreground cursor-pointer">
              <input v-model="stage.useGpuHub" :disabled="!stage.required && !stage.enabled" type="checkbox" class="rounded" />
              <span>GPU Hub</span>
            </label>
          </div>
        </div>
      </div>

      <p v-if="errorMsg" class="text-[11px] text-destructive">{{ errorMsg }}</p>
      <p v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</p>

      <div class="flex items-center justify-between">
        <Button
          v-if="activeRun && activeRun.status === 'running'"
          variant="outline"
          size="sm"
          @click="abortActiveRun"
          class="h-8 text-xs text-destructive"
        >
          Abort Active Run
        </Button>
        <div v-else />

        <Button size="sm" :disabled="launching" @click="launchAssemble" class="h-8 text-xs">
          {{ launching ? 'Launching...' : 'Launch Nio Assemble' }}
        </Button>
      </div>

      <!-- Active / Latest Run Timeline -->
      <div v-if="activeRun" class="rounded-lg border border-border bg-muted/10 p-3 flex flex-col gap-2">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-foreground truncate">
            Latest Run: {{ activeRun.goal }}
          </span>
          <Badge variant="outline" class="text-[10px]" :class="statusBadgeClass(activeRun.status)">
            {{ activeRun.status }}
          </Badge>
        </div>
        <div class="grid grid-cols-2 sm:grid-cols-4 gap-1.5">
          <div
            v-for="st in activeRun.stages"
            :key="st.config.role"
            class="rounded border border-border bg-card px-2 py-1.5 flex flex-col gap-0.5"
          >
            <div class="flex items-center justify-between gap-1">
              <span class="text-[10px] font-semibold uppercase text-foreground">{{ st.config.role }}</span>
              <Badge variant="outline" class="text-[9px]" :class="statusBadgeClass(st.status)">
                {{ st.status }}
              </Badge>
            </div>
            <span class="text-[10px] font-mono text-muted-foreground truncate">
              {{ st.config.agent }} @ {{ deskStore.deskLabel(st.config.desk_id) }}
            </span>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
