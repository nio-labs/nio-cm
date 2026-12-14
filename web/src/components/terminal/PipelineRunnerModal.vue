<script setup lang="ts">
import { computed, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useSettingsStore } from '../../stores/settingsStore'
import {
  usePipelineStore,
  type Pipeline,
  type PipelineStep,
  type StepRunStatus,
} from '../../stores/pipelineStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Add01Icon, Delete02Icon } from '@hugeicons/core-free-icons'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const settingsStore = useSettingsStore()
const pipelineStore = usePipelineStore()

const selectedId = ref<string>(pipelineStore.allPipelines[0]?.id ?? '')
const selectedPipeline = computed<Pipeline | undefined>(() =>
  pipelineStore.allPipelines.find((p) => p.id === selectedId.value)
)

const isEditing = ref(false)
const draftName = ref('')
const draftDesc = ref('')
const draftSteps = ref<PipelineStep[]>([])
const formError = ref('')

function startNewPipeline() {
  formError.value = ''
  isEditing.value = true
  draftName.value = ''
  draftDesc.value = ''
  draftSteps.value = [
    {
      id: `s_${Date.now()}_1`,
      name: 'Step 1',
      type: 'command',
      deskId: 'local',
      cwd: '~',
      command: '',
      condition: 'always',
    },
  ]
}

function addDraftStep() {
  draftSteps.value.push({
    id: `s_${Date.now()}_${draftSteps.value.length + 1}`,
    name: `Step ${draftSteps.value.length + 1}`,
    type: 'agent_prompt',
    deskId: 'local',
    cwd: '~',
    command: '{{prev_output}}',
    agentCommand: 'any',
    condition: 'on_failure',
  })
}

function removeDraftStep(idx: number) {
  if (draftSteps.value.length <= 1) return
  draftSteps.value.splice(idx, 1)
}

function saveDraftPipeline() {
  formError.value = ''
  if (!draftName.value.trim()) {
    formError.value = 'Pipeline name is required.'
    return
  }
  if (draftSteps.value.some((s) => !s.command.trim())) {
    formError.value = 'Every step needs a command or prompt.'
    return
  }
  const saved = pipelineStore.savePipeline({
    name: draftName.value,
    description: draftDesc.value,
    steps: draftSteps.value,
  })
  if (saved) {
    selectedId.value = saved.id
    isEditing.value = false
  }
}

function statusBadgeClass(status?: StepRunStatus): string {
  switch (status) {
    case 'running':
      return 'border-primary/50 bg-primary/10 text-primary'
    case 'success':
      return 'border-emerald-500/50 bg-emerald-500/10 text-emerald-500'
    case 'failed':
      return 'border-destructive/50 bg-destructive/10 text-destructive'
    case 'skipped':
      return 'border-border bg-muted text-muted-foreground'
    default:
      return 'border-border text-muted-foreground'
  }
}

function handleDelete(id: string) {
  pipelineStore.deletePipeline(id)
  if (selectedId.value === id) {
    selectedId.value = pipelineStore.allPipelines[0]?.id ?? ''
  }
}
</script>

<template>
  <AppModal
    title="Agentic Pipeline Runner"
    description="Chain shell commands and AI agent prompts across Desks with conditional on-success / on-failure routing."
    max-width-class="max-w-3xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Top Selector & Actions -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2 flex-1 min-w-[220px]">
          <select
            v-model="selectedId"
            :disabled="isEditing || pipelineStore.isRunning"
            class="h-8 flex-1 rounded-md border border-border bg-background px-2 text-xs text-foreground"
          >
            <option v-for="p in pipelineStore.allPipelines" :key="p.id" :value="p.id">
              {{ p.name }}{{ p.builtin ? ' (Preset)' : '' }}
            </option>
          </select>

          <Button
            v-if="selectedPipeline && !selectedPipeline.builtin && !isEditing"
            variant="ghost"
            size="icon"
            @click="handleDelete(selectedPipeline.id)"
            title="Delete pipeline"
            class="h-8 w-8 text-muted-foreground hover:text-destructive"
          >
            <HugeiconsIcon :icon="Delete02Icon" class="w-3.5 h-3.5" />
          </Button>
        </div>

        <div class="flex items-center gap-1.5">
          <Button
            v-if="!isEditing"
            variant="outline"
            size="sm"
            @click="startNewPipeline"
            :disabled="pipelineStore.isRunning"
            class="h-8 text-xs"
          >
            <HugeiconsIcon :icon="Add01Icon" class="w-3.5 h-3.5 mr-1" />
            New Pipeline
          </Button>

          <Button
            v-if="!isEditing && selectedPipeline && !pipelineStore.isRunning"
            size="sm"
            @click="pipelineStore.runPipeline(selectedPipeline.id)"
            class="h-8 text-xs"
          >
            Run Pipeline
          </Button>
          <Button
            v-else-if="pipelineStore.isRunning"
            variant="outline"
            size="sm"
            @click="pipelineStore.stopRun()"
            class="h-8 text-xs text-destructive"
          >
            Stop
          </Button>
        </div>
      </div>

      <!-- Create Pipeline Form -->
      <div v-if="isEditing" class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-3">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>Pipeline Name</span>
            <input
              v-model="draftName"
              type="text"
              placeholder="e.g. Deploy &amp; Verify"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            />
          </label>
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground">
            <span>Description (optional)</span>
            <input
              v-model="draftDesc"
              type="text"
              placeholder="e.g. Build on VPS, notify agent on fail"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            />
          </label>
        </div>

        <div class="flex flex-col gap-2 max-h-64 overflow-y-auto pr-0.5">
          <div
            v-for="(step, idx) in draftSteps"
            :key="step.id"
            class="rounded-md border border-border bg-card p-2.5 flex flex-col gap-2"
          >
            <div class="flex flex-wrap items-center gap-2">
              <span class="text-[10px] font-mono text-muted-foreground">#{{ idx + 1 }}</span>
              <input
                v-model="step.name"
                type="text"
                placeholder="Step name"
                class="h-7 flex-1 min-w-[120px] rounded border border-border bg-background px-2 text-xs"
              />
              <select v-model="step.type" class="h-7 rounded border border-border bg-background px-1.5 text-[11px]">
                <option value="command">Shell Command</option>
                <option value="agent_prompt">Agent Prompt</option>
              </select>
              <select
                v-if="idx > 0"
                v-model="step.condition"
                class="h-7 rounded border border-border bg-background px-1.5 text-[11px]"
              >
                <option value="on_success">On Success</option>
                <option value="on_failure">On Failure</option>
                <option value="always">Always</option>
              </select>
              <Button
                v-if="draftSteps.length > 1"
                variant="ghost"
                size="icon"
                @click="removeDraftStep(idx)"
                class="h-7 w-7 text-muted-foreground hover:text-destructive"
              >
                <HugeiconsIcon :icon="Delete02Icon" class="w-3.5 h-3.5" />
              </Button>
            </div>

            <div class="flex flex-wrap items-center gap-2">
              <select v-model="step.deskId" class="h-7 rounded border border-border bg-background px-1.5 text-[11px]">
                <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
                  Desk: {{ d.name }}
                </option>
              </select>
              <input
                v-if="step.type === 'command'"
                v-model="step.cwd"
                type="text"
                placeholder="CWD (~)"
                class="h-7 w-32 rounded border border-border bg-background px-2 text-[11px] font-mono"
              />
              <select
                v-else
                v-model="step.agentCommand"
                class="h-7 rounded border border-border bg-background px-1.5 text-[11px]"
              >
                <option value="any">Agent: Any Idle</option>
                <option v-for="ag in settingsStore.availableAgents" :key="ag.command" :value="ag.command">
                  Agent: {{ ag.label }}
                </option>
              </select>
              <input
                v-model="step.command"
                type="text"
                :placeholder="step.type === 'command' ? 'Command (supports {{prev_output}})' : 'Agent prompt (supports {{prev_output}})'"
                class="h-7 flex-1 min-w-[200px] rounded border border-border bg-background px-2 text-[11px] font-mono"
              />
            </div>
          </div>
        </div>

        <p v-if="formError" class="text-[11px] text-destructive">{{ formError }}</p>

        <div class="flex items-center justify-between">
          <Button variant="outline" size="sm" @click="addDraftStep" class="h-7 text-[11px]">
            + Add Step
          </Button>
          <div class="flex items-center gap-2">
            <Button variant="ghost" size="sm" @click="isEditing = false" class="h-7 text-[11px]">
              Cancel
            </Button>
            <Button size="sm" @click="saveDraftPipeline" class="h-7 text-[11px]">
              Save Pipeline
            </Button>
          </div>
        </div>
      </div>

      <!-- Selected Pipeline Steps & Live Run Results -->
      <div v-else-if="selectedPipeline" class="flex flex-col gap-2">
        <p v-if="selectedPipeline.description" class="text-[11px] text-muted-foreground">
          {{ selectedPipeline.description }}
        </p>

        <div class="flex flex-col gap-2 max-h-80 overflow-y-auto pr-0.5">
          <div
            v-for="(step, idx) in selectedPipeline.steps"
            :key="step.id"
            class="rounded-lg border border-border bg-card p-3 flex flex-col gap-1.5"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <span class="text-[10px] font-mono text-muted-foreground">#{{ idx + 1 }}</span>
                <span class="text-xs font-semibold text-foreground truncate">{{ step.name }}</span>
                <Badge variant="outline" class="text-[9px]">
                  {{ step.type === 'command' ? 'Shell' : `Agent (${step.agentCommand || 'any'})` }}
                </Badge>
                <Badge variant="outline" class="text-[9px]">
                  {{ deskStore.deskLabel(step.deskId) }}
                </Badge>
                <Badge v-if="idx > 0" variant="outline" class="text-[9px]">
                  {{ step.condition }}
                </Badge>
              </div>

              <div class="flex items-center gap-1.5 shrink-0">
                <span
                  v-if="pipelineStore.activeRunPipelineId === selectedPipeline.id && pipelineStore.stepResults[step.id]?.durationMs !== undefined"
                  class="text-[10px] font-mono text-muted-foreground tabular-nums"
                >
                  {{ pipelineStore.stepResults[step.id].durationMs }}ms
                </span>
                <Badge
                  v-if="pipelineStore.activeRunPipelineId === selectedPipeline.id && pipelineStore.stepResults[step.id]"
                  variant="outline"
                  class="text-[10px]"
                  :class="statusBadgeClass(pipelineStore.stepResults[step.id].status)"
                >
                  {{ pipelineStore.stepResults[step.id].status }}
                </Badge>
              </div>
            </div>

            <div class="rounded bg-muted/40 px-2 py-1 text-[11px] font-mono text-muted-foreground truncate">
              {{ step.command }}
            </div>

            <pre
              v-if="pipelineStore.activeRunPipelineId === selectedPipeline.id && pipelineStore.stepResults[step.id]?.output"
              class="mt-1 max-h-28 overflow-auto rounded bg-background border border-border/70 p-2 text-[10px] font-mono text-foreground whitespace-pre-wrap"
            >{{ pipelineStore.stepResults[step.id].output }}</pre>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
