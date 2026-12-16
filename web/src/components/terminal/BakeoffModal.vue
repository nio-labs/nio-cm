<script setup lang="ts">
import { onMounted, reactive, ref } from 'vue'
import { useBakeoffStore, type BakeoffContenderInput } from '../../stores/bakeoffStore'
import { useAssembleStore } from '../../stores/assembleStore'
import { useDeskStore } from '../../stores/deskStore'
import { useSessionStore } from '../../stores/sessionStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const bakeoffStore = useBakeoffStore()
const assembleStore = useAssembleStore()
const deskStore = useDeskStore()
const sessionStore = useSessionStore()

const prompt = ref('')
const cwd = ref(sessionStore.activeSession?.cwd || '~')

const contenders = reactive<BakeoffContenderInput[]>([
  { id: 'A', agent: 'claude', desk_id: 'local', model: '', extra_flags: '', use_gpu_hub: false },
  { id: 'B', agent: 'codex', desk_id: 'local', model: '', extra_flags: '', use_gpu_hub: false },
])

const AGENTS = ['nio', 'agy', 'claude', 'codex', 'gemini', 'opencode', 'aider']

onMounted(async () => {
  await bakeoffStore.loadRuns()
  void assembleStore.probeDesks(deskStore.desks.map((d) => d.id))
})

async function handleLaunch() {
  await bakeoffStore.launchBakeoff({
    prompt: prompt.value,
    cwd: cwd.value,
    contenders: contenders.map((c) => ({ ...c })),
  })
}

function handleJump(id: string) {
  bakeoffStore.jumpToContenderPane(id)
  emit('close')
}
</script>

<template>
  <AppModal
    title="Side-by-Side Agent Bake-Off"
    description="Run one prompt across two agents in isolated worktrees, compare diffs, and apply the winner."
    maxWidth="4xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Prompt & Workspace -->
      <div class="grid grid-cols-1 md:grid-cols-3 gap-2">
        <div class="md:col-span-2 flex flex-col gap-1">
          <label class="text-[11px] font-medium text-muted-foreground">Task Prompt</label>
          <input
            v-model="prompt"
            placeholder="e.g. Add rate limiting middleware with unit tests"
            class="h-8 rounded-md border border-border bg-background px-2.5 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary"
          />
        </div>
        <div class="flex flex-col gap-1">
          <label class="text-[11px] font-medium text-muted-foreground">Repository Path (cwd)</label>
          <input
            v-model="cwd"
            placeholder="~/project"
            class="h-8 rounded-md border border-border bg-background px-2.5 text-xs font-mono text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary"
          />
        </div>
      </div>

      <!-- Contenders A & B -->
      <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
        <div
          v-for="c in contenders"
          :key="c.id"
          class="rounded-lg border border-border bg-card/70 p-3 flex flex-col gap-2"
        >
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-foreground">Contender {{ c.id }}</span>
            <label class="flex items-center gap-1.5 text-[11px] text-muted-foreground cursor-pointer">
              <input type="checkbox" v-model="c.use_gpu_hub" class="rounded border-border" />
              GPU Hub
            </label>
          </div>
          <div class="grid grid-cols-2 gap-2">
            <div class="flex flex-col gap-1">
              <label class="text-[10px] text-muted-foreground">Agent</label>
              <select
                v-model="c.agent"
                class="h-7 rounded-md border border-border bg-background px-2 text-xs text-foreground"
              >
                <option v-for="a in AGENTS" :key="a" :value="a">{{ a }}</option>
              </select>
            </div>
            <div class="flex flex-col gap-1">
              <label class="text-[10px] text-muted-foreground">Desk</label>
              <select
                v-model="c.desk_id"
                class="h-7 rounded-md border border-border bg-background px-2 text-xs text-foreground"
              >
                <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
                  {{ d.name || d.id }}
                </option>
              </select>
            </div>
          </div>
          <div class="grid grid-cols-2 gap-2">
            <input
              v-model="c.model"
              placeholder="Model (optional)"
              class="h-7 rounded-md border border-border bg-background px-2 text-[11px] font-mono text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary"
            />
            <input
              v-model="c.extra_flags"
              placeholder="Extra flags (optional)"
              class="h-7 rounded-md border border-border bg-background px-2 text-[11px] font-mono text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary"
            />
          </div>
        </div>
      </div>

      <div class="flex items-center justify-between gap-2">
        <div class="text-xs">
          <span v-if="bakeoffStore.errorMsg" class="text-destructive">{{ bakeoffStore.errorMsg }}</span>
          <span v-else-if="bakeoffStore.statusMsg" class="text-emerald-500">{{ bakeoffStore.statusMsg }}</span>
        </div>
        <Button size="sm" :disabled="bakeoffStore.launching" @click="handleLaunch">
          {{ bakeoffStore.launching ? 'Spawning...' : 'Start Bake-Off' }}
        </Button>
      </div>

      <!-- Active / Latest Bake-Off Comparison -->
      <div v-if="bakeoffStore.activeRun" class="rounded-lg border border-border bg-muted/10 p-3 flex flex-col gap-3">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2 min-w-0">
            <span class="text-xs font-semibold text-foreground truncate">
              {{ bakeoffStore.activeRun.prompt }}
            </span>
            <Badge variant="outline" class="text-[10px] shrink-0">
              {{ bakeoffStore.activeRun.status }}
            </Badge>
          </div>
          <div class="flex items-center gap-2 shrink-0">
            <Button
              v-if="bakeoffStore.activeRun.status === 'running'"
              variant="outline"
              size="sm"
              class="h-7 text-[11px]"
              :disabled="bakeoffStore.comparing"
              @click="bakeoffStore.compareRun(bakeoffStore.activeRun.id)"
            >
              {{ bakeoffStore.comparing ? 'Comparing...' : 'Compare Diffs ↻' }}
            </Button>
            <Button
              v-if="bakeoffStore.activeRun.status === 'running'"
              variant="ghost"
              size="sm"
              class="h-7 text-[11px] text-destructive"
              @click="bakeoffStore.discardRun(bakeoffStore.activeRun.id)"
            >
              Discard All
            </Button>
          </div>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
          <div
            v-for="c in bakeoffStore.activeRun.contenders"
            :key="c.config.id"
            class="rounded border bg-card p-3 flex flex-col gap-2"
            :class="c.status === 'winner' ? 'border-emerald-500/60' : 'border-border'"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-1.5">
                <span class="text-xs font-bold text-foreground">Contender {{ c.config.id }}</span>
                <span class="text-[11px] font-mono text-muted-foreground">{{ c.config.agent }}</span>
              </div>
              <Badge variant="outline" class="text-[10px]">{{ c.status }}</Badge>
            </div>

            <div class="flex items-center gap-3 text-[11px] font-mono">
              <span class="text-muted-foreground">{{ c.files_changed }} files</span>
              <span class="text-emerald-500">+{{ c.additions }}</span>
              <span class="text-destructive">-{{ c.deletions }}</span>
            </div>

            <div v-if="c.changed_files.length > 0" class="text-[10px] font-mono text-muted-foreground max-h-16 overflow-y-auto">
              <div v-for="f in c.changed_files" :key="f" class="truncate">• {{ f }}</div>
            </div>

            <pre
              v-if="c.diff_preview"
              class="text-[10px] font-mono bg-background/70 border border-border rounded p-2 max-h-32 overflow-auto whitespace-pre-wrap"
            >{{ c.diff_preview }}</pre>

            <div class="flex items-center justify-between gap-2 pt-1">
              <button
                v-if="bakeoffStore.contenderPaneIds[c.config.id]"
                type="button"
                @click="handleJump(c.config.id)"
                class="text-[11px] font-medium text-primary hover:underline"
              >
                Jump to Pane →
              </button>
              <Button
                v-if="bakeoffStore.activeRun.status === 'running'"
                size="sm"
                class="h-7 text-[11px] ml-auto"
                :disabled="bakeoffStore.picking"
                @click="bakeoffStore.pickWinner(bakeoffStore.activeRun.id, c.config.id)"
              >
                Pick {{ c.config.id }} as Winner ✓
              </Button>
            </div>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
