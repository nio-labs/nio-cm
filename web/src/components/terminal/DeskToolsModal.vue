<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useSettingsStore } from '../../stores/settingsStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { FolderOpenIcon } from '@hugeicons/core-free-icons'

const props = defineProps<{
  initialTab?: 'worktrees' | 'vault' | 'cron' | 'tools'
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()

const activeTab = ref<'worktrees' | 'vault' | 'cron' | 'tools'>(props.initialTab || 'worktrees')
const selectedDeskId = ref('local')
const errorMsg = ref('')
const statusMsg = ref('')

const focusedPane = computed(() => {
  const id = gridStore.focusedPaneId
  return gridStore.activePanes.find((p) => p.id === id) || gridStore.activePanes[0] || null
})

// Worktrees state
const wtCwd = ref(focusedPane.value?.cwd && focusedPane.value.cwd !== '~' ? focusedPane.value.cwd : '')
const wtBranch = ref('')
const worktrees = ref<Array<{ path: string; head: string; branch: string }>>([])

async function loadWorktrees() {
  errorMsg.value = ''
  if (!wtCwd.value.trim()) {
    worktrees.value = []
    return
  }
  try {
    const url = deskStore.deskHttpUrl(
      selectedDeskId.value,
      `/api/worktrees?cwd=${encodeURIComponent(wtCwd.value.trim())}`
    )
    const res = await fetch(url)
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to list git worktrees'
      worktrees.value = []
      return
    }
    worktrees.value = Array.isArray(data.worktrees) ? data.worktrees : []
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to query worktrees'
  }
}

async function createWorktreeAndSpawn() {
  if (!wtCwd.value.trim() || !wtBranch.value.trim()) return
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/worktrees'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: wtCwd.value.trim(), branch: wtBranch.value.trim() }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to create worktree'
      return
    }
    statusMsg.value = `Created worktree ${data.branch} at ${data.path}`
    wtBranch.value = ''
    await loadWorktrees()
    gridStore.addPane(settingsStore.activeAgentCommand, undefined, selectedDeskId.value)
  } catch (err: any) {
    errorMsg.value = err?.message || 'Worktree creation failed'
  }
}

async function removeWorktree(wtPath: string) {
  try {
    const url = deskStore.deskHttpUrl(
      selectedDeskId.value,
      `/api/worktrees?cwd=${encodeURIComponent(wtCwd.value.trim())}&path=${encodeURIComponent(wtPath)}`
    )
    await fetch(url, { method: 'DELETE' })
    await loadWorktrees()
  } catch (_) {}
}

// Env Vault state
const vaultProjects = ref<Record<string, Record<string, string>>>({})
const vaultProjectName = ref('')
const vaultRawEnv = ref('')
const vaultApplyCwd = ref(wtCwd.value)

async function loadVault() {
  errorMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/vault'))
    const data = await res.json()
    if (data?.ok) {
      vaultProjects.value = data.projects || {}
    }
  } catch (_) {}
}

async function saveVaultProject() {
  if (!vaultProjectName.value.trim()) return
  const entries: Record<string, string> = {}
  for (const line of vaultRawEnv.value.split(/\r?\n/)) {
    const trimmed = line.trim()
    if (!trimmed || trimmed.startsWith('#')) continue
    const eq = trimmed.indexOf('=')
    if (eq > 0) {
      entries[trimmed.slice(0, eq).trim()] = trimmed.slice(eq + 1).trim()
    }
  }
  const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/vault'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ project: vaultProjectName.value.trim(), entries }),
  })
  const data = await res.json()
  if (data?.ok) {
    statusMsg.value = `Saved .env vault for "${vaultProjectName.value.trim()}".`
    vaultProjectName.value = ''
    vaultRawEnv.value = ''
    await loadVault()
  }
}

async function applyVaultToCwd(project: string) {
  if (!vaultApplyCwd.value.trim()) {
    errorMsg.value = 'Enter target folder path to write .env'
    return
  }
  const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/vault/apply'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ project, cwd: vaultApplyCwd.value.trim() }),
  })
  const data = await res.json()
  if (data?.ok) {
    statusMsg.value = `Wrote ${data.count} env vars to ${data.path}`
  } else {
    errorMsg.value = data?.error || 'Failed to apply .env'
  }
}

async function deleteVault(project: string) {
  await fetch(
    deskStore.deskHttpUrl(selectedDeskId.value, `/api/vault/${encodeURIComponent(project)}`),
    { method: 'DELETE' }
  )
  await loadVault()
}

// Cron Jobs state
interface CronJob {
  id: string
  name: string
  command: string
  cwd: string
  interval_minutes: number
  enabled: boolean
  save_to_memory: boolean
  notify_on_error?: boolean
  notify_on_success?: boolean
  last_status: string
  last_output: string
}
const cronJobs = ref<CronJob[]>([])
const cronName = ref('')
const cronCommand = ref('')
const cronCwd = ref(wtCwd.value || '~')
const cronInterval = ref(60)
const cronSaveMemory = ref(true)
const cronNotifyError = ref(true)
const cronNotifySuccess = ref(false)

async function loadCron() {
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/cron'))
    const data = await res.json()
    if (data?.ok) cronJobs.value = data.jobs || []
  } catch (_) {}
}

async function createCronJob() {
  if (!cronName.value.trim() || !cronCommand.value.trim()) return
  const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/cron'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      name: cronName.value.trim(),
      command: cronCommand.value.trim(),
      cwd: cronCwd.value.trim() || '~',
      interval_minutes: cronInterval.value,
      save_to_memory: cronSaveMemory.value,
      notify_on_error: cronNotifyError.value,
      notify_on_success: cronNotifySuccess.value,
    }),
  })
  const data = await res.json()
  if (data?.ok) {
    cronName.value = ''
    cronCommand.value = ''
    statusMsg.value = 'Scheduled job created.'
    await loadCron()
  }
}

async function runCronNow(id: string) {
  statusMsg.value = 'Running job…'
  const res = await fetch(
    deskStore.deskHttpUrl(selectedDeskId.value, `/api/cron/${encodeURIComponent(id)}/run`),
    { method: 'POST' }
  )
  const data = await res.json()
  if (data?.ok) {
    statusMsg.value = `Job finished (${data.job.last_status}).`
    await loadCron()
  }
}

async function toggleCron(id: string) {
  await fetch(
    deskStore.deskHttpUrl(selectedDeskId.value, `/api/cron/${encodeURIComponent(id)}/toggle`),
    { method: 'POST' }
  )
  await loadCron()
}

async function deleteCron(id: string) {
  await fetch(
    deskStore.deskHttpUrl(selectedDeskId.value, `/api/cron/${encodeURIComponent(id)}`),
    { method: 'DELETE' }
  )
  await loadCron()
}

// Tool Packs state
const toolName = ref('')
const toolCommand = ref('')
const toolDesc = ref('')
const toolExposeMcp = ref(true)
const toolExposePalette = ref(true)
const toolPacksSource = ref('')
const toolPacks = ref<
  Array<{
    name: string
    description: string
    command: string
    category: string
    expose_mcp: boolean
    expose_palette: boolean
  }>
>([])

async function loadToolPacks() {
  errorMsg.value = ''
  const cwd = wtCwd.value.trim()
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        selectedDeskId.value,
        `/api/toolpacks${cwd ? `?cwd=${encodeURIComponent(cwd)}` : ''}`
      )
    )
    const data = await res.json()
    if (data?.ok) {
      toolPacks.value = Array.isArray(data.tools) ? data.tools : []
      toolPacksSource.value = data.source || ''
    }
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to load tool packs'
  }
}

async function saveToolPack() {
  errorMsg.value = ''
  statusMsg.value = ''
  if (!toolName.value.trim() || !toolCommand.value.trim()) {
    errorMsg.value = 'Tool name and command are required.'
    return
  }
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/toolpacks'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: wtCwd.value.trim() || null,
        tool: {
          name: toolName.value.trim(),
          description: toolDesc.value.trim(),
          command: toolCommand.value.trim(),
          category: 'Tool Pack',
          expose_mcp: toolExposeMcp.value,
          expose_palette: toolExposePalette.value,
        },
      }),
    })
    const data = await res.json()
    if (!data?.ok) {
      errorMsg.value = data?.error || 'Failed to save tool'
      return
    }
    toolName.value = ''
    toolCommand.value = ''
    toolDesc.value = ''
    statusMsg.value = `Saved to ${data.path}`
    await loadToolPacks()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to save tool'
  }
}

function reloadActiveTab() {
  errorMsg.value = ''
  statusMsg.value = ''
  if (activeTab.value === 'worktrees') loadWorktrees()
  else if (activeTab.value === 'vault') loadVault()
  else if (activeTab.value === 'cron') loadCron()
  else loadToolPacks()
}

onMounted(() => {
  reloadActiveTab()
})
</script>

<template>
  <AppModal
    title="Desk Automation &amp; Isolation"
    description="Git Worktrees for parallel agents, .env Vault, and Scheduled Jobs."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="FolderOpenIcon" class="w-4 h-4" />
    </template>

    <div class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-1 rounded-lg bg-muted/60 p-1 text-[11px]">
          <button
            v-for="tab in [
              { id: 'worktrees', label: 'Git Worktrees' },
              { id: 'vault', label: '.env Vault' },
              { id: 'cron', label: 'Scheduled Jobs' },
              { id: 'tools', label: 'Tool Packs' },
            ]"
            :key="tab.id"
            type="button"
            @click="activeTab = tab.id as any; reloadActiveTab()"
            :class="[
              'rounded-md px-2.5 py-1 font-medium transition-colors',
              activeTab === tab.id ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground'
            ]"
          >
            {{ tab.label }}
          </button>
        </div>

        <select
          v-model="selectedDeskId"
          @change="reloadActiveTab()"
          class="px-2.5 py-1 rounded-md border border-border bg-background text-foreground text-xs outline-none"
        >
          <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">{{ d.name }}</option>
        </select>
      </div>

      <div v-if="errorMsg" class="text-[11px] text-destructive bg-destructive/10 border border-destructive/30 rounded-md px-3 py-2">{{ errorMsg }}</div>
      <div v-if="statusMsg" class="text-[11px] text-primary bg-primary/10 border border-primary/30 rounded-md px-3 py-2">{{ statusMsg }}</div>

      <!-- Tab 1: Git Worktrees -->
      <div v-if="activeTab === 'worktrees'" class="space-y-3">
        <div class="flex items-center gap-2">
          <input
            v-model="wtCwd"
            type="text"
            placeholder="Git repo folder (e.g. D:\nio-labs\nio-cm)"
            class="flex-1 px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none"
          />
          <Button variant="outline" size="sm" @click="loadWorktrees">Load</Button>
        </div>

        <div class="flex items-center gap-2">
          <input
            v-model="wtBranch"
            type="text"
            placeholder="New branch (e.g. feat/agent-2)"
            class="flex-1 px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none"
          />
          <Button variant="default" size="sm" :disabled="!wtCwd.trim() || !wtBranch.trim()" @click="createWorktreeAndSpawn">
            Create Worktree &amp; Spawn Agent
          </Button>
        </div>

        <div class="max-h-56 overflow-y-auto rounded-lg border border-border/70 divide-y divide-border/50">
          <div v-if="worktrees.length === 0" class="py-6 text-center text-xs text-muted-foreground">
            Enter a Git repository path and click Load.
          </div>
          <div v-for="wt in worktrees" :key="wt.path" class="flex items-center justify-between gap-2 px-3 py-2 text-xs">
            <div class="min-w-0 flex-1">
              <div class="font-medium text-foreground">{{ wt.branch }} <span class="text-[10px] text-muted-foreground font-mono">{{ wt.head }}</span></div>
              <div class="text-[10px] text-muted-foreground font-mono truncate">{{ wt.path }}</div>
            </div>
            <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive" @click="removeWorktree(wt.path)">Remove</Button>
          </div>
        </div>
      </div>

      <!-- Tab 2: .env Vault -->
      <div v-else-if="activeTab === 'vault'" class="space-y-3">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <input
            v-model="vaultProjectName"
            type="text"
            placeholder="Project name (e.g. nio-cm)"
            class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none"
          />
          <input
            v-model="vaultApplyCwd"
            type="text"
            placeholder="Apply .env target folder…"
            class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none"
          />
        </div>
        <textarea
          v-model="vaultRawEnv"
          rows="3"
          placeholder="KEY=value&#10;API_TOKEN=..."
          class="w-full p-2.5 rounded-md border border-border bg-background text-xs font-mono outline-none"
        ></textarea>
        <Button variant="default" size="sm" :disabled="!vaultProjectName.trim()" @click="saveVaultProject">Save to Vault</Button>

        <div class="max-h-44 overflow-y-auto rounded-lg border border-border/70 divide-y divide-border/50">
          <div v-for="(entries, proj) in vaultProjects" :key="proj" class="flex items-center justify-between gap-2 px-3 py-2 text-xs">
            <div>
              <span class="font-medium text-foreground">{{ proj }}</span>
              <span class="ml-2 text-[10px] text-muted-foreground">{{ Object.keys(entries).length }} vars</span>
            </div>
            <div class="flex items-center gap-1">
              <Button variant="outline" size="sm" class="h-6 text-[10px]" @click="applyVaultToCwd(String(proj))">Write .env</Button>
              <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive" @click="deleteVault(String(proj))">Delete</Button>
            </div>
          </div>
        </div>
      </div>

      <!-- Tab 3: Scheduled Jobs -->
      <div v-else-if="activeTab === 'cron'" class="space-y-3">
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
          <input v-model="cronName" type="text" placeholder="Job name" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none" />
          <input v-model="cronCwd" type="text" placeholder="Working folder" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none" />
          <input v-model.number="cronInterval" type="number" min="1" placeholder="Every (mins)" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none" />
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <input v-model="cronCommand" type="text" placeholder="Command (e.g. git pull && cargo test)" class="flex-1 min-w-[200px] px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none" />
          <label class="flex items-center gap-1.5 text-[11px] shrink-0">
            <input type="checkbox" v-model="cronSaveMemory" class="accent-primary" />
            <span>Log to NioDB</span>
          </label>
          <label class="flex items-center gap-1.5 text-[11px] shrink-0" title="Send configured webhook alert when this job fails or times out">
            <input type="checkbox" v-model="cronNotifyError" class="accent-primary" />
            <span>Alert on fail</span>
          </label>
          <label class="flex items-center gap-1.5 text-[11px] shrink-0" title="Send configured webhook alert when this job succeeds">
            <input type="checkbox" v-model="cronNotifySuccess" class="accent-primary" />
            <span>Alert on ok</span>
          </label>
          <Button variant="default" size="sm" :disabled="!cronName.trim() || !cronCommand.trim()" @click="createCronJob">Add Job</Button>
        </div>

        <div class="max-h-48 overflow-y-auto rounded-lg border border-border/70 divide-y divide-border/50">
          <div v-if="cronJobs.length === 0" class="py-6 text-center text-xs text-muted-foreground">No scheduled jobs yet.</div>
          <div v-for="job in cronJobs" :key="job.id" class="p-2.5 space-y-1 text-xs">
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <span class="font-medium truncate">{{ job.name }}</span>
                <Badge variant="outline" class="text-[10px]">every {{ job.interval_minutes }}m</Badge>
                <Badge v-if="job.notify_on_error || job.notify_on_success" variant="outline" class="text-[10px] border-amber-500/40 text-amber-500">
                  {{ job.notify_on_success && job.notify_on_error ? 'Alert: All' : job.notify_on_success ? 'Alert: OK' : 'Alert: Fail' }}
                </Badge>
                <Badge :variant="job.last_status === 'ok' ? 'default' : 'secondary'" class="text-[10px]">{{ job.last_status }}</Badge>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <Button variant="outline" size="sm" class="h-6 text-[10px]" @click="runCronNow(job.id)">Run Now</Button>
                <Button variant="ghost" size="sm" class="h-6 text-[10px]" @click="toggleCron(job.id)">{{ job.enabled ? 'Pause' : 'Resume' }}</Button>
                <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive" @click="deleteCron(job.id)">Delete</Button>
              </div>
            </div>
            <div class="text-[10px] font-mono text-muted-foreground truncate">$ {{ job.command }}</div>
          </div>
        </div>
      </div>

      <!-- Tool Packs Tab -->
      <div v-else class="space-y-3">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <input
            v-model="toolName"
            type="text"
            placeholder="Tool name (e.g. run_tests)"
            class="h-8 px-2.5 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
          />
          <input
            v-model="toolCommand"
            type="text"
            placeholder="Command (e.g. cargo test)"
            class="h-8 px-2.5 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
          />
        </div>
        <div class="flex flex-wrap items-center gap-3 text-[11px]">
          <input
            v-model="toolDesc"
            type="text"
            placeholder="Description (optional)"
            class="flex-1 min-w-[180px] h-8 px-2.5 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
          />
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input v-model="toolExposeMcp" type="checkbox" class="accent-primary" />
            <span>MCP</span>
          </label>
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input v-model="toolExposePalette" type="checkbox" class="accent-primary" />
            <span>Palette</span>
          </label>
          <Button variant="default" size="sm" @click="saveToolPack">Save Tool</Button>
        </div>
        <p v-if="toolPacksSource" class="text-[10px] font-mono text-muted-foreground truncate">
          Target: {{ toolPacksSource }}
        </p>
        <div class="max-h-56 overflow-y-auto space-y-1.5">
          <div v-if="toolPacks.length === 0" class="text-[11px] text-muted-foreground py-2">
            No custom tool packs yet. Add one above to expose it to MCP agents &amp; Command Palette.
          </div>
          <div
            v-for="t in toolPacks"
            :key="t.name"
            class="rounded-md border border-border bg-muted/30 p-2 space-y-1"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <span class="text-xs font-mono font-medium text-foreground truncate">{{ t.name }}</span>
                <Badge v-if="t.expose_mcp" variant="outline" class="text-[9px]">MCP</Badge>
                <Badge v-if="t.expose_palette" variant="secondary" class="text-[9px]">Palette</Badge>
              </div>
              <span v-if="t.description" class="text-[10px] text-muted-foreground truncate">{{ t.description }}</span>
            </div>
            <div class="text-[10px] font-mono text-muted-foreground truncate">$ {{ t.command }}</div>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
