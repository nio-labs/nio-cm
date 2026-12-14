<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { CodeIcon } from '@hugeicons/core-free-icons'

interface DiffLine {
  kind: 'ctx' | 'add' | 'del'
  text: string
}

interface DiffHunk {
  header: string
  new_start: number
  patch: string
  lines: DiffLine[]
}

interface DiffFile {
  path: string
  status: string
  staged: boolean
  additions: number
  deletions: number
  hunks: DiffHunk[]
}

const props = defineProps<{
  cwd: string
  deskId: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'openEditor', path: string, line: number): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const ws = useWebSocket()

const cwdInput = ref(props.cwd && props.cwd !== '~' ? props.cwd : '')
const files = ref<DiffFile[]>([])
const selectedIdx = ref(0)
const loading = ref(false)
const errorMsg = ref('')
const statusMsg = ref('')
const feedbackHunkIdx = ref<number | null>(null)
const feedbackText = ref('')

const selectedFile = computed(() => files.value[selectedIdx.value] || null)

async function loadDiff() {
  if (!cwdInput.value.trim()) {
    files.value = []
    return
  }
  loading.value = true
  errorMsg.value = ''
  try {
    const url = deskStore.deskHttpUrl(
      props.deskId,
      `/api/git/diff?cwd=${encodeURIComponent(cwdInput.value.trim())}`
    )
    const res = await fetch(url)
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to load git diff'
      files.value = []
      return
    }
    files.value = Array.isArray(data.files) ? data.files : []
    if (selectedIdx.value >= files.value.length) selectedIdx.value = 0
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to load git diff'
  } finally {
    loading.value = false
  }
}

async function toggleStageFile(file: DiffFile) {
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(props.deskId, '/api/git/stage'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: cwdInput.value.trim(),
        path: file.path,
        unstage: file.staged,
      }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Git stage operation failed'
      return
    }
    statusMsg.value = file.staged ? `Unstaged ${file.path}` : `Staged ${file.path}`
    await loadDiff()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Stage request failed'
  }
}

async function applyHunk(hunk: DiffHunk, mode: 'stage' | 'unstage' | 'revert') {
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(props.deskId, '/api/git/apply-hunk'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: cwdInput.value.trim(),
        patch: hunk.patch,
        mode,
      }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || `Failed to ${mode} hunk`
      return
    }
    statusMsg.value = `Hunk ${mode}d.`
    await loadDiff()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Apply hunk failed'
  }
}

async function sendHunkToAgent(file: DiffFile, hunk: DiffHunk) {
  const note = feedbackText.value.trim() || 'Please review and improve this hunk.'
  const prompt = `Revise ${file.path}:${hunk.new_start}\nFeedback: ${note}\n\n\`\`\`diff\n${hunk.patch}\`\`\``
  const agentPane = gridStore.activePanes.find((p) => settingsStore.isAgentCommand(p.shell))
  if (agentPane) {
    await ws.sendCommand(
      'pty_write',
      { sessionId: agentPane.sessionId, data: `${prompt}\r` },
      agentPane.deskId || 'local'
    )
    gridStore.setFocused(agentPane.id)
    feedbackHunkIdx.value = null
    feedbackText.value = ''
    emit('close')
    return
  }
  const spawned = gridStore.addPane(settingsStore.activeAgentCommand, undefined, props.deskId)
  if (spawned) {
    feedbackHunkIdx.value = null
    feedbackText.value = ''
    emit('close')
    setTimeout(() => {
      ws.sendCommand(
        'pty_write',
        { sessionId: spawned.sessionId, data: `${prompt}\r` },
        spawned.deskId || 'local'
      ).catch(() => {})
    }, 1500)
  }
}

onMounted(() => {
  loadDiff()
})
</script>

<template>
  <AppModal
    title="Interactive Git Diff &amp; Hunk Review"
    description="Inspect agent edits, stage or revert individual hunks, or request targeted revisions."
    maxWidthClass="max-w-4xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="CodeIcon" class="w-4 h-4" />
    </template>

    <div class="space-y-3">
      <div class="flex items-center gap-2">
        <input
          v-model="cwdInput"
          type="text"
          placeholder="Git repository path…"
          @keyup.enter="loadDiff"
          class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background text-xs font-mono outline-none focus:border-primary"
        />
        <Button variant="outline" size="sm" :disabled="loading" @click="loadDiff">
          {{ loading ? 'Loading…' : 'Refresh Diff' }}
        </Button>
      </div>

      <div v-if="errorMsg" class="text-[11px] text-destructive bg-destructive/10 border border-destructive/30 rounded-md px-3 py-2">{{ errorMsg }}</div>
      <div v-if="statusMsg" class="text-[11px] text-primary bg-primary/10 border border-primary/30 rounded-md px-3 py-2">{{ statusMsg }}</div>

      <div v-if="files.length === 0 && !loading" class="py-10 text-center text-xs text-muted-foreground border border-dashed border-border rounded-lg">
        Working tree clean (or enter a valid Git repo folder above).
      </div>

      <div v-else class="grid grid-cols-1 md:grid-cols-3 gap-3 h-[420px]">
        <!-- Left: Changed Files -->
        <div class="border border-border/70 rounded-lg overflow-y-auto divide-y divide-border/50 bg-muted/20">
          <button
            v-for="(f, idx) in files"
            :key="`${f.path}-${f.staged}`"
            type="button"
            @click="selectedIdx = idx; feedbackHunkIdx = null"
            class="w-full px-2.5 py-2 text-left hover:bg-muted/60 transition-colors space-y-1"
            :class="idx === selectedIdx ? 'bg-primary/10 border-l-2 border-l-primary' : ''"
          >
            <div class="flex items-center justify-between gap-1.5">
              <span class="text-[11px] font-mono font-medium truncate text-foreground">{{ f.path }}</span>
              <Badge :variant="f.staged ? 'default' : 'outline'" class="text-[9px] shrink-0">
                {{ f.staged ? 'Staged' : f.status }}
              </Badge>
            </div>
            <div class="flex items-center gap-2 text-[10px] font-mono tabular-nums">
              <span class="text-emerald-500">+{{ f.additions }}</span>
              <span class="text-rose-500">-{{ f.deletions }}</span>
            </div>
          </button>
        </div>

        <!-- Right: Hunks -->
        <div class="md:col-span-2 border border-border/70 rounded-lg overflow-y-auto p-2.5 space-y-3 bg-background">
          <template v-if="selectedFile">
            <div class="flex flex-wrap items-center justify-between gap-2 pb-2 border-b border-border/60">
              <span class="text-xs font-mono font-semibold truncate">{{ selectedFile.path }}</span>
              <div class="flex items-center gap-1.5">
                <Button variant="outline" size="sm" class="h-6 text-[10px]" @click="toggleStageFile(selectedFile)">
                  {{ selectedFile.staged ? 'Unstage File' : 'Stage File' }}
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 text-[10px]"
                  @click="emit('openEditor', selectedFile.path, selectedFile.hunks[0]?.new_start || 1)"
                >
                  Open in Editor
                </Button>
              </div>
            </div>

            <div v-if="selectedFile.hunks.length === 0" class="py-6 text-center text-xs text-muted-foreground">
              Untracked or binary file — click <strong>Stage File</strong> to track it.
            </div>

            <div
              v-for="(hunk, hIdx) in selectedFile.hunks"
              :key="hIdx"
              class="rounded-md border border-border/70 overflow-hidden"
            >
              <div class="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 bg-muted/40 border-b border-border/50 text-[10px]">
                <code class="font-mono text-muted-foreground">{{ hunk.header }}</code>
                <div class="flex items-center gap-1">
                  <Button
                    variant="outline"
                    size="sm"
                    class="h-5 px-1.5 text-[10px]"
                    @click="applyHunk(hunk, selectedFile.staged ? 'unstage' : 'stage')"
                  >
                    {{ selectedFile.staged ? 'Unstage Hunk' : 'Stage Hunk' }}
                  </Button>
                  <Button
                    v-if="!selectedFile.staged"
                    variant="ghost"
                    size="sm"
                    class="h-5 px-1.5 text-[10px] text-destructive"
                    @click="applyHunk(hunk, 'revert')"
                  >
                    Revert Hunk
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    class="h-5 px-1.5 text-[10px] text-primary"
                    @click="feedbackHunkIdx = feedbackHunkIdx === hIdx ? null : hIdx"
                  >
                    Ask AI
                  </Button>
                </div>
              </div>

              <div v-if="feedbackHunkIdx === hIdx" class="p-2 bg-primary/5 border-b border-primary/20 flex items-center gap-2">
                <input
                  v-model="feedbackText"
                  type="text"
                  placeholder="Tell the AI agent how to revise this hunk…"
                  @keyup.enter="sendHunkToAgent(selectedFile, hunk)"
                  class="flex-1 h-7 px-2 rounded border border-border bg-background text-xs outline-none focus:border-primary"
                />
                <Button variant="default" size="sm" class="h-7 text-[11px]" @click="sendHunkToAgent(selectedFile, hunk)">
                  Send to Agent
                </Button>
              </div>

              <div class="font-mono text-[11px] leading-5 overflow-x-auto">
                <div
                  v-for="(line, lIdx) in hunk.lines"
                  :key="lIdx"
                  class="px-2.5 whitespace-pre"
                  :class="{
                    'bg-emerald-500/15 text-emerald-700 dark:text-emerald-300': line.kind === 'add',
                    'bg-rose-500/15 text-rose-700 dark:text-rose-300': line.kind === 'del',
                    'text-foreground/80': line.kind === 'ctx',
                  }"
                >{{ line.kind === 'add' ? '+' : line.kind === 'del' ? '-' : ' ' }}{{ line.text }}</div>
              </div>
            </div>
          </template>
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
