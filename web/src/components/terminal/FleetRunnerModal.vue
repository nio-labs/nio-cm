<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { FLEET_PRESETS, useFleetStore, type FleetMode, type FleetPresetId, type FleetRunRecord, type FleetTargetRecord } from '../../stores/fleetStore'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const fleetStore = useFleetStore()

const focusedCwd = computed(() => {
  const p = gridStore.activePanes.find((x) => x.id === gridStore.focusedPaneId)
  return p?.cwd || '.'
})

const preset = ref<FleetPresetId>('playwright')
const mode = ref<FleetMode>('matrix')
const command = ref('npx playwright test')
const cwd = ref(focusedCwd.value)
const setupCmd = ref('')
const teardownCmd = ref('')
const vaultProject = ref('')
const useWorktree = ref(true)
const warmRunner = ref(false)
const syncPatch = ref(false)
const timeoutSecs = ref(900)
const selectedDeskIds = ref<string[]>(deskStore.desks.map((d) => d.id))
const expandedJobId = ref<string | null>(null)

watch(preset, (id) => {
  const found = FLEET_PRESETS.find((p) => p.id === id)
  if (found && found.command) {
    command.value = found.command
  }
})

onMounted(() => {
  fleetStore.loadRuns()
  if (selectedDeskIds.value.length) {
    fleetStore.probeDesks(selectedDeskIds.value, cwd.value)
  }
})

function toggleDesk(id: string) {
  if (selectedDeskIds.value.includes(id)) {
    selectedDeskIds.value = selectedDeskIds.value.filter((d) => d !== id)
  } else {
    selectedDeskIds.value = [...selectedDeskIds.value, id]
  }
}

function selectAllDesks() {
  selectedDeskIds.value = deskStore.desks.map((d) => d.id)
}

async function handleProbe() {
  await fleetStore.probeDesks(selectedDeskIds.value, cwd.value)
}

async function handleRun() {
  await fleetStore.launchFleetRun({
    preset: preset.value,
    mode: mode.value,
    deskIds: selectedDeskIds.value,
    cwd: cwd.value,
    command: command.value,
    setupCmd: setupCmd.value,
    teardownCmd: teardownCmd.value,
    useWorktree: useWorktree.value,
    warmRunner: warmRunner.value,
    syncPatch: syncPatch.value,
    timeoutSecs: timeoutSecs.value,
    vaultProject: vaultProject.value,
  })
}

function fixWithAssemble(run: FleetRunRecord, target: FleetTargetRecord) {
  const snippet = (target.output_tail || '').slice(-1200)
  const goal = `Fix failure from Fleet ${run.mode} run on Desk "${target.desk_name}" (${target.command}, exit ${target.exit_code}):\n\n${snippet}`
  window.dispatchEvent(
    new CustomEvent('nio:open-assemble', {
      detail: { goal, cwd: target.effective_cwd || run.cwd },
    })
  )
}

function artifactDownloadUrl(runId: string, deskId: string, relPath: string): string {
  return deskStore.deskHttpUrl(
    deskId,
    `/api/fleet/artifacts/download?run_id=${encodeURIComponent(runId)}&desk_id=${encodeURIComponent(deskId)}&path=${encodeURIComponent(relPath)}`
  )
}

const activeRun = computed<FleetRunRecord | null>(() => fleetStore.runs[0] || null)
const hasFailedTargets = computed(() =>
  Boolean(activeRun.value?.targets.some((t) => ['failed', 'timed_out', 'aborted'].includes(t.status)))
)
const activeArtifacts = computed(() =>
  activeRun.value ? fleetStore.artifactsByRun[activeRun.value.id] || [] : []
)
const activeScreenshots = computed(() =>
  activeArtifacts.value.filter((a) => a.kind === 'screenshot')
)
const activeMetrics = computed(() =>
  activeRun.value ? fleetStore.metricsByRun[activeRun.value.id] || null : null
)
const activeReport = computed(() =>
  activeRun.value ? fleetStore.reportsByRun[activeRun.value.id] || null : null
)
const cronStatus = ref('')

async function handleScheduleNightly() {
  cronStatus.value = ''
  const ok = await fleetStore.scheduleNightlyCron(command.value, cwd.value, preset.value)
  cronStatus.value = ok ? 'Scheduled nightly at 02:00 (0 2 * * *)' : 'Failed to schedule cron job'
}

function statusVariant(status: string): 'default' | 'secondary' | 'destructive' | 'outline' {
  if (status === 'passed') return 'default'
  if (status === 'failed' || status === 'timed_out' || status === 'aborted') return 'destructive'
  return 'secondary'
}
</script>

<template>
  <AppModal
    title="Distributed Fleet Runner"
    subtitle="Run Playwright, Vitest, Cargo, or custom commands across 2, 3, or all Desks simultaneously"
    maxWidthClass="max-w-3xl"
    @close="emit('close')"
  >
    <div class="space-y-4 text-xs">
      <!-- Presets & Mode -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-1.5">
          <span class="text-[11px] font-medium text-muted-foreground mr-1">Preset:</span>
          <button
            v-for="p in FLEET_PRESETS"
            :key="p.id"
            type="button"
            @click="preset = p.id"
            class="rounded-md border px-2.5 py-1 text-[11px] transition-colors"
            :class="
              preset === p.id
                ? 'border-primary bg-primary/15 text-primary font-medium'
                : 'border-border bg-background text-muted-foreground hover:text-foreground'
            "
          >
            {{ p.label }}
          </button>
        </div>

        <div class="inline-flex rounded-md border border-border bg-muted/30 p-0.5 text-[11px]">
          <button
            type="button"
            @click="mode = 'matrix'"
            class="rounded px-2 py-0.5 transition-colors"
            :class="mode === 'matrix' ? 'bg-background text-foreground font-medium shadow-sm' : 'text-muted-foreground'"
          >
            Matrix
          </button>
          <button
            type="button"
            @click="mode = 'shard'"
            class="rounded px-2 py-0.5 transition-colors"
            :class="mode === 'shard' ? 'bg-background text-foreground font-medium shadow-sm' : 'text-muted-foreground'"
          >
            Shard (1/N)
          </button>
        </div>
      </div>

      <!-- Target Desks + Probe -->
      <div class="space-y-1.5">
        <div class="flex items-center justify-between">
          <label class="font-medium text-foreground">
            Target Desks ({{ selectedDeskIds.length }}/{{ deskStore.desks.length }})
          </label>
          <div class="flex items-center gap-2">
            <button type="button" class="text-[11px] text-primary hover:underline" @click="selectAllDesks">
              Select all
            </button>
            <Button variant="outline" size="sm" :disabled="fleetStore.probing" @click="handleProbe">
              {{ fleetStore.probing ? 'Probing...' : 'Probe Desks' }}
            </Button>
          </div>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
          <button
            v-for="d in deskStore.desks"
            :key="d.id"
            type="button"
            @click="toggleDesk(d.id)"
            class="flex items-center justify-between rounded-md border px-2.5 py-1.5 text-left transition-colors"
            :class="
              selectedDeskIds.includes(d.id)
                ? 'border-primary bg-primary/10 text-foreground'
                : 'border-border bg-muted/20 text-muted-foreground'
            "
          >
            <div class="min-w-0">
              <div class="font-medium truncate">{{ d.name }}</div>
              <div class="text-[10px] text-muted-foreground truncate">
                {{ fleetStore.probes[d.id]?.os || d.os || 'desk' }}
                <span v-if="fleetStore.probes[d.id]?.cwd_exists === false" class="text-destructive">
                  · missing cwd
                </span>
              </div>
            </div>
            <div class="flex items-center gap-1 shrink-0">
              <Badge
                v-if="fleetStore.probes[d.id]?.ok"
                variant="secondary"
                class="text-[10px]"
              >
                Ready
              </Badge>
              <Badge
                v-else-if="fleetStore.probes[d.id] && !fleetStore.probes[d.id]?.ok"
                variant="destructive"
                class="text-[10px]"
              >
                Offline
              </Badge>
            </div>
          </button>
        </div>
      </div>

      <!-- Command + CWD -->
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
        <div class="sm:col-span-2 space-y-1">
          <label class="font-medium text-foreground">Command</label>
          <input
            v-model="command"
            type="text"
            placeholder="npx playwright test"
            class="w-full h-8 px-2.5 rounded-md border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
          />
        </div>
        <div class="space-y-1">
          <label class="font-medium text-foreground">Working Directory</label>
          <input
            v-model="cwd"
            type="text"
            placeholder="."
            class="w-full h-8 px-2.5 rounded-md border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
          />
        </div>
      </div>

      <!-- Lifecycle + Vault -->
      <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
        <div class="space-y-1">
          <label class="font-medium text-muted-foreground">Setup cmd (optional)</label>
          <input
            v-model="setupCmd"
            type="text"
            placeholder="pnpm build"
            class="w-full h-8 px-2.5 rounded-md border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
          />
        </div>
        <div class="space-y-1">
          <label class="font-medium text-muted-foreground">Teardown cmd (always runs)</label>
          <input
            v-model="teardownCmd"
            type="text"
            placeholder="docker compose down"
            class="w-full h-8 px-2.5 rounded-md border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
          />
        </div>
        <div class="space-y-1">
          <label class="font-medium text-muted-foreground">Vault Project (optional)</label>
          <input
            v-model="vaultProject"
            type="text"
            placeholder="e.g. staging"
            class="w-full h-8 px-2.5 rounded-md border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
          />
        </div>
      </div>

      <!-- Isolation & Safety Toggles -->
      <div class="flex flex-wrap items-center gap-4 text-[11px]">
        <label class="flex items-center gap-1.5 cursor-pointer">
          <input v-model="useWorktree" type="checkbox" class="accent-primary" />
          <span>Isolate in git worktree</span>
        </label>
        <label class="flex items-center gap-1.5 cursor-pointer">
          <input v-model="warmRunner" type="checkbox" class="accent-primary" />
          <span>Warm runner (keep worktree cache)</span>
        </label>
        <label class="flex items-center gap-1.5 cursor-pointer">
          <input v-model="syncPatch" type="checkbox" class="accent-primary" />
          <span>Sync uncommitted diff to Desks</span>
        </label>
        <label class="flex items-center gap-1.5">
          <span class="text-muted-foreground">Timeout (s):</span>
          <input
            v-model.number="timeoutSecs"
            type="number"
            min="10"
            max="7200"
            class="w-16 h-6 px-1.5 rounded border border-border bg-background font-mono text-[11px]"
          />
        </label>
      </div>

      <div v-if="fleetStore.error" class="text-[11px] text-destructive">{{ fleetStore.error }}</div>

      <!-- Live Matrix Board -->
      <div v-if="activeRun" class="space-y-2 rounded-md border border-border bg-muted/20 p-2.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="font-medium text-foreground">
            Latest {{ activeRun.mode === 'shard' ? 'Sharded' : 'Matrix' }}:
            <span class="font-mono text-primary">{{ activeRun.command }}</span>
          </div>
          <div class="flex items-center gap-1.5">
            <Button
              v-if="hasFailedTargets && !fleetStore.running"
              variant="outline"
              size="sm"
              @click="fleetStore.retryFailedTargets(activeRun)"
            >
              Retry Failed
            </Button>
            <Button
              v-if="!fleetStore.running"
              variant="outline"
              size="sm"
              :disabled="fleetStore.collectingArtifacts"
              @click="fleetStore.collectArtifacts(activeRun)"
            >
              {{ fleetStore.collectingArtifacts ? 'Collecting...' : 'Collect Artifacts' }}
            </Button>
            <Button
              v-if="!fleetStore.running"
              variant="outline"
              size="sm"
              @click="fleetStore.aggregateRunMetrics(activeRun)"
            >
              Aggregate Metrics
            </Button>
            <Button
              v-if="fleetStore.running"
              variant="destructive"
              size="sm"
              @click="fleetStore.abortRun(activeRun)"
            >
              Abort All
            </Button>
          </div>
        </div>

        <div class="space-y-1.5">
          <div
            v-for="t in activeRun.targets"
            :key="t.job_id"
            class="rounded border border-border bg-background px-2.5 py-2 space-y-1.5"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <span class="font-medium text-foreground truncate">{{ t.desk_name }}</span>
                <Badge :variant="statusVariant(t.status)" class="text-[10px]">
                  {{ t.status }}
                </Badge>
                <span v-if="t.exit_code !== null" class="text-[10px] font-mono text-muted-foreground">
                  exit {{ t.exit_code }}
                </span>
                <span v-if="t.duration_ms" class="text-[10px] text-muted-foreground">
                  {{ (t.duration_ms / 1000).toFixed(1) }}s
                </span>
              </div>
              <div class="flex items-center gap-2 shrink-0">
                <button
                  v-if="t.status === 'failed' || t.status === 'timed_out'"
                  type="button"
                  class="rounded bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary hover:bg-primary/25"
                  @click="fixWithAssemble(activeRun, t)"
                >
                  Fix with Assemble
                </button>
                <button
                  type="button"
                  class="text-[10px] text-primary hover:underline"
                  @click="expandedJobId = expandedJobId === t.job_id ? null : t.job_id"
                >
                  {{ expandedJobId === t.job_id ? 'Hide Logs' : 'View Logs' }}
                </button>
              </div>
            </div>
            <pre
              v-if="expandedJobId === t.job_id"
              class="max-h-40 overflow-auto rounded bg-muted/40 p-2 font-mono text-[10px] text-foreground whitespace-pre-wrap"
            >{{ t.output_tail || '(no output yet)' }}</pre>
          </div>
        </div>

        <!-- Aggregated Load / GPU Benchmark Summary -->
        <div
          v-if="activeMetrics"
          class="grid grid-cols-2 sm:grid-cols-4 gap-2 rounded border border-border bg-background p-2 text-[11px]"
        >
          <div>
            <div class="text-[10px] text-muted-foreground">Total RPS</div>
            <div class="font-mono font-medium">{{ activeMetrics.total_rps.toFixed(1) }}</div>
          </div>
          <div>
            <div class="text-[10px] text-muted-foreground">Avg p95 / Max p99</div>
            <div class="font-mono font-medium">
              {{ activeMetrics.avg_p95_ms.toFixed(1) }}ms / {{ activeMetrics.max_p99_ms.toFixed(1) }}ms
            </div>
          </div>
          <div>
            <div class="text-[10px] text-muted-foreground">GPU Eval tok/s</div>
            <div class="font-mono font-medium">{{ activeMetrics.total_tok_s.toFixed(1) }}</div>
          </div>
          <div>
            <div class="text-[10px] text-muted-foreground">Error Rate</div>
            <div class="font-mono font-medium">{{ activeMetrics.avg_error_rate.toFixed(2) }}%</div>
          </div>
        </div>

        <!-- Parsed Test Report Summary & Failure Tags -->
        <div
          v-if="activeReport"
          class="space-y-1.5 rounded border border-border bg-background p-2 text-[11px]"
        >
          <div class="flex flex-wrap items-center gap-2">
            <span class="font-medium text-foreground">Parsed Report:</span>
            <Badge variant="default" class="text-[10px]">{{ activeReport.passed }} passed</Badge>
            <Badge v-if="activeReport.failed" variant="destructive" class="text-[10px]">
              {{ activeReport.failed }} failed
            </Badge>
            <Badge v-if="activeReport.flaky" variant="secondary" class="text-[10px]">
              {{ activeReport.flaky }} flaky
            </Badge>
            <Badge v-if="activeReport.skipped" variant="outline" class="text-[10px]">
              {{ activeReport.skipped }} skipped
            </Badge>
          </div>
          <div v-if="activeReport.failures.length" class="max-h-28 overflow-y-auto space-y-1 pt-1">
            <div
              v-for="(f, idx) in activeReport.failures"
              :key="`${f.name}-${idx}`"
              class="flex items-center justify-between gap-2 rounded bg-muted/30 px-2 py-1 text-[10px]"
            >
              <span class="truncate font-mono text-foreground">{{ f.name }}</span>
              <Badge variant="outline" class="text-[9px] shrink-0 uppercase">{{ f.tag }}</Badge>
            </div>
          </div>
        </div>

        <!-- Collected Artifacts & Cross-OS Screenshots -->
        <div v-if="activeArtifacts.length" class="space-y-1.5 pt-1 border-t border-border/60">
          <div class="text-[11px] font-medium text-foreground">
            Verified Artifacts ({{ activeArtifacts.length }})
          </div>
          <div class="max-h-24 overflow-y-auto space-y-0.5">
            <div
              v-for="a in activeArtifacts"
              :key="`${a.desk_id}:${a.rel_path}`"
              class="flex items-center justify-between gap-2 text-[10px] font-mono text-muted-foreground"
            >
              <a
                :href="artifactDownloadUrl(a.run_id, a.desk_id, a.rel_path)"
                target="_blank"
                rel="noopener"
                class="truncate text-primary hover:underline"
              >
                [{{ a.desk_id }}] {{ a.rel_path }}
              </a>
              <span class="shrink-0">sha256:{{ a.sha256.slice(0, 12) }}…</span>
            </div>
          </div>
          <div v-if="activeScreenshots.length" class="grid grid-cols-2 sm:grid-cols-3 gap-2 pt-1">
            <div
              v-for="s in activeScreenshots"
              :key="`img-${s.desk_id}-${s.rel_path}`"
              class="rounded border border-border bg-background p-1 space-y-1"
            >
              <div class="text-[10px] font-medium truncate text-muted-foreground">
                {{ s.desk_id }} · {{ s.rel_path.split('/').pop() }}
              </div>
              <img
                :src="artifactDownloadUrl(s.run_id, s.desk_id, s.rel_path)"
                :alt="s.rel_path"
                class="w-full h-24 object-contain rounded bg-muted/20"
              />
            </div>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <div class="flex flex-wrap items-center gap-2 mr-auto">
        <Button variant="ghost" size="sm" @click="fleetStore.pruneRetention(50, 7)">
          Prune Old Runs
        </Button>
        <Button variant="outline" size="sm" :disabled="!command.trim()" @click="handleScheduleNightly">
          Schedule Nightly (02:00)
        </Button>
        <span v-if="cronStatus" class="text-[11px] text-emerald-500">{{ cronStatus }}</span>
      </div>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
      <Button
        variant="default"
        size="sm"
        :disabled="fleetStore.running || !selectedDeskIds.length || !command.trim()"
        @click="handleRun"
      >
        {{ fleetStore.running ? 'Running Matrix...' : `Run on ${selectedDeskIds.length} Desk(s)` }}
      </Button>
    </template>
  </AppModal>
</template>
