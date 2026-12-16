<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface GitFileEntry {
  path: string
  index_status: string
  worktree_status: string
  staged: boolean
  unstaged: boolean
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()

const focusedPane = computed(
  () => gridStore.activePanes.find((p) => p.id === gridStore.focusedPaneId) || gridStore.activePanes[0]
)
const activeDeskId = computed(() => focusedPane.value?.deskId || 'local')
const activeCwd = ref(focusedPane.value?.cwd || '.')

const branch = ref('')
const files = ref<GitFileEntry[]>([])
const selectedFile = ref<GitFileEntry | null>(null)
const diffText = ref('')
const commitMessage = ref('')
const loading = ref(false)
const busyAction = ref(false)
const statusMsg = ref('')
const error = ref('')

async function loadStatus() {
  loading.value = true
  error.value = ''
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(activeDeskId.value, `/api/git/status?cwd=${encodeURIComponent(activeCwd.value)}`)
    )
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      files.value = []
      return
    }
    branch.value = data.branch || ''
    files.value = Array.isArray(data.files) ? data.files : []
    if (files.value.length && !selectedFile.value) {
      await selectFile(files.value[0])
    }
  } catch (e: any) {
    error.value = e?.message || 'Failed to read git status'
  } finally {
    loading.value = false
  }
}

async function selectFile(f: GitFileEntry) {
  selectedFile.value = f
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        activeDeskId.value,
        `/api/git/file-diff?cwd=${encodeURIComponent(activeCwd.value)}&path=${encodeURIComponent(f.path)}&staged=${f.staged && !f.unstaged ? 'true' : 'false'}`
      )
    )
    const data = await res.json()
    diffText.value = data?.diff || '(no diff)'
  } catch {
    diffText.value = ''
  }
}

async function toggleStage(path: string, staged: boolean) {
  busyAction.value = true
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/stage'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value, path, unstage: !staged }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Stage action failed'
      return
    }
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

async function commitChanges(push: boolean) {
  if (!commitMessage.value.trim()) return
  busyAction.value = true
  error.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/commit'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        message: commitMessage.value,
        push,
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Commit failed'
      return
    }
    commitMessage.value = ''
    statusMsg.value = push ? 'Committed & pushed!' : 'Committed!'
    selectedFile.value = null
    diffText.value = ''
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

onMounted(() => {
  loadStatus()
})
</script>

<template>
  <AppModal
    title="Git Stage & Diff Panel"
    :subtitle="`${deskStore.deskLabel(activeDeskId)} · ${activeCwd}${branch ? ` (${branch})` : ''}`"
    maxWidthClass="max-w-4xl"
    @close="emit('close')"
  >
    <div class="space-y-3 text-xs">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Button variant="outline" size="sm" :disabled="busyAction" @click="toggleStage('*', true)">
            Stage All
          </Button>
          <Button variant="outline" size="sm" :disabled="busyAction" @click="toggleStage('*', false)">
            Unstage All
          </Button>
        </div>
        <Button variant="ghost" size="sm" :disabled="loading" @click="loadStatus">
          {{ loading ? 'Refreshing…' : 'Refresh' }}
        </Button>
      </div>

      <div v-if="error" class="rounded border border-destructive/40 bg-destructive/10 px-2.5 py-1.5 text-[11px] text-destructive">
        {{ error }}
      </div>
      <div v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</div>

      <div class="grid grid-cols-1 md:grid-cols-5 gap-3 min-h-[16rem]">
        <!-- Changed Files -->
        <div class="md:col-span-2 max-h-72 overflow-y-auto rounded border border-border bg-muted/20 p-1.5 space-y-1">
          <div v-if="!files.length" class="py-8 text-center text-muted-foreground">
            Working tree clean.
          </div>
          <div
            v-for="f in files"
            :key="f.path"
            @click="selectFile(f)"
            class="flex items-center justify-between gap-1.5 rounded px-2 py-1.5 cursor-pointer transition-colors"
            :class="selectedFile?.path === f.path ? 'bg-primary/15 text-foreground' : 'hover:bg-muted/60'"
          >
            <div class="min-w-0 flex-1">
              <div class="font-mono text-[11px] truncate">{{ f.path }}</div>
              <div class="flex items-center gap-1 mt-0.5">
                <Badge v-if="f.staged" variant="default" class="text-[9px] h-4 px-1">Staged</Badge>
                <Badge v-if="f.unstaged" variant="outline" class="text-[9px] h-4 px-1">
                  {{ f.index_status === '?' ? 'Untracked' : 'Modified' }}
                </Badge>
              </div>
            </div>
            <div class="flex items-center gap-1 shrink-0" @click.stop>
              <Button
                v-if="f.unstaged"
                variant="outline"
                size="sm"
                :disabled="busyAction"
                @click="toggleStage(f.path, true)"
              >
                +
              </Button>
              <Button
                v-if="f.staged"
                variant="ghost"
                size="sm"
                :disabled="busyAction"
                @click="toggleStage(f.path, false)"
              >
                −
              </Button>
            </div>
          </div>
        </div>

        <!-- Unified Diff Preview -->
        <div class="md:col-span-3 max-h-72 overflow-auto rounded border border-border bg-background p-2.5 font-mono text-[11px] whitespace-pre-wrap">
          <template v-if="diffText">
            <div
              v-for="(line, i) in diffText.split('\n')"
              :key="i"
              :class="
                line.startsWith('+') && !line.startsWith('+++')
                  ? 'text-emerald-500'
                  : line.startsWith('-') && !line.startsWith('---')
                    ? 'text-red-400'
                    : line.startsWith('@@')
                      ? 'text-primary'
                      : 'text-muted-foreground'
              "
            >
              {{ line }}
            </div>
          </template>
          <span v-else class="text-muted-foreground">Select a file to inspect its diff.</span>
        </div>
      </div>

      <!-- Commit Bar -->
      <div class="flex flex-wrap items-center gap-2 pt-1">
        <input
          v-model="commitMessage"
          type="text"
          placeholder="Commit message (e.g. feat: add global search)…"
          class="flex-1 min-w-[200px] h-8 px-2.5 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
        />
        <Button
          variant="outline"
          size="sm"
          :disabled="busyAction || !commitMessage.trim()"
          @click="commitChanges(false)"
        >
          Commit
        </Button>
        <Button
          variant="default"
          size="sm"
          :disabled="busyAction || !commitMessage.trim()"
          @click="commitChanges(true)"
        >
          Commit & Push
        </Button>
      </div>
    </div>

    <template #footer>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
