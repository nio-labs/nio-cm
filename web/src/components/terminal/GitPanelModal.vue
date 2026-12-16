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

interface DiffHunk {
  header: string
  patch: string
  lines: string[]
  staged: boolean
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
const branches = ref<string[]>([])
const newBranchName = ref('')
const showNewBranch = ref(false)
const showCompare = ref(false)
const compareBase = ref('main')
const compareCommits = ref<string[]>([])
const compareDiffStat = ref('')
const confirmDiscardPath = ref<string | null>(null)
const files = ref<GitFileEntry[]>([])
const selectedFile = ref<GitFileEntry | null>(null)
const diffText = ref('')
const fileHunks = ref<DiffHunk[]>([])
const commitMessage = ref('')
const loading = ref(false)
const busyAction = ref(false)
const statusMsg = ref('')
const error = ref('')

async function loadBranches() {
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(activeDeskId.value, `/api/git/branches?cwd=${encodeURIComponent(activeCwd.value)}`)
    )
    const data = await res.json()
    if (res.ok && data?.ok) {
      if (data.current) branch.value = data.current
      branches.value = Array.isArray(data.branches) ? data.branches : []
    }
  } catch {
    // ignore branch list failures in offline mode
  }
}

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
    await loadBranches()
    if (files.value.length) {
      const stillExists = files.value.find((f) => f.path === selectedFile.value?.path)
      await selectFile(stillExists || files.value[0])
    } else {
      selectedFile.value = null
      diffText.value = ''
      fileHunks.value = []
    }
  } catch (e: any) {
    error.value = e?.message || 'Failed to read git status'
  } finally {
    loading.value = false
  }
}

async function checkoutBranch(target: string, create = false) {
  const b = target.trim()
  if (!b) return
  busyAction.value = true
  error.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/checkout'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value, branch: b, create }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Branch switch failed'
      return
    }
    showNewBranch.value = false
    newBranchName.value = ''
    statusMsg.value = `Switched to ${b}`
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

async function syncRepo(mode: 'fetch' | 'pull') {
  busyAction.value = true
  error.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/sync'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value, mode }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `Git ${mode} failed`
      return
    }
    statusMsg.value = data.output || `Git ${mode} complete`
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

async function discardFile(f: GitFileEntry) {
  busyAction.value = true
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/discard'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        path: f.path,
        untracked: f.index_status === '?',
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Discard failed'
      return
    }
    confirmDiscardPath.value = null
    statusMsg.value = `Discarded ${f.path}`
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

async function loadCompare() {
  busyAction.value = true
  error.value = ''
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        activeDeskId.value,
        `/api/git/compare?cwd=${encodeURIComponent(activeCwd.value)}&base=${encodeURIComponent(compareBase.value)}`
      )
    )
    const data = await res.json()
    if (res.ok && data?.ok) {
      compareBase.value = data.base || compareBase.value
      compareCommits.value = Array.isArray(data.commits) ? data.commits : []
      compareDiffStat.value = data.diff_stat || ''
    } else {
      error.value = data?.error || 'Compare failed'
    }
  } finally {
    busyAction.value = false
  }
}

async function copyPrSummary() {
  const lines = [
    `## Branch: ${branch.value || 'HEAD'} → ${compareBase.value}`,
    '',
    '### Commits',
    ...(compareCommits.value.length ? compareCommits.value.map((c) => `- ${c}`) : ['- (no commits ahead)']),
    '',
    '### Diff Stat',
    '```',
    compareDiffStat.value || '(no diff)',
    '```',
  ]
  try {
    await navigator.clipboard.writeText(lines.join('\n'))
    statusMsg.value = 'Copied PR summary to clipboard!'
  } catch {
    error.value = 'Clipboard copy failed'
  }
}

async function draftCommitMessage() {
  busyAction.value = true
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/draft-commit'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value }),
    })
    const data = await res.json()
    if (res.ok && data?.ok && data.message) {
      commitMessage.value = data.message
    }
  } finally {
    busyAction.value = false
  }
}

async function applyHunk(hunk: DiffHunk, mode: 'stage' | 'unstage' | 'revert') {
  busyAction.value = true
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/git/apply-hunk'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value, patch: hunk.patch, mode }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `Hunk ${mode} failed`
      return
    }
    await loadStatus()
  } finally {
    busyAction.value = false
  }
}

async function selectFile(f: GitFileEntry) {
  selectedFile.value = f
  fileHunks.value = []
  try {
    const [rawRes, structuredRes] = await Promise.all([
      fetch(
        deskStore.deskHttpUrl(
          activeDeskId.value,
          `/api/git/file-diff?cwd=${encodeURIComponent(activeCwd.value)}&path=${encodeURIComponent(f.path)}&staged=${f.staged && !f.unstaged ? 'true' : 'false'}`
        )
      ),
      fetch(
        deskStore.deskHttpUrl(activeDeskId.value, `/api/git/diff?cwd=${encodeURIComponent(activeCwd.value)}`)
      ),
    ])
    const data = await rawRes.json()
    diffText.value = data?.diff || '(no diff)'
    const structured = await structuredRes.json().catch(() => null)
    if (structured?.ok && Array.isArray(structured.files)) {
      const hunks: DiffHunk[] = []
      for (const df of structured.files) {
        if (df.path === f.path && Array.isArray(df.hunks)) {
          for (const h of df.hunks) {
            if (h.patch) {
              hunks.push({
                header: h.header || '@@',
                patch: h.patch,
                lines: typeof h.content === 'string' ? h.content.split('\n') : String(h.patch).split('\n'),
                staged: Boolean(df.staged),
              })
            }
          }
        }
      }
      fileHunks.value = hunks
    }
  } catch {
    diffText.value = ''
    fileHunks.value = []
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
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-1.5">
          <select
            v-if="branches.length"
            :value="branch"
            :disabled="busyAction"
            @change="checkoutBranch(($event.target as HTMLSelectElement).value)"
            class="h-7 px-2 rounded border border-border bg-background text-[11px] font-mono outline-none focus:border-primary"
            title="Switch branch"
          >
            <option v-for="b in branches" :key="b" :value="b">{{ b }}</option>
          </select>
          <Button variant="ghost" size="sm" @click="showNewBranch = !showNewBranch">+ Branch</Button>
          <Button variant="outline" size="sm" :disabled="busyAction" @click="syncRepo('fetch')">Fetch</Button>
          <Button variant="outline" size="sm" :disabled="busyAction" @click="syncRepo('pull')">Pull</Button>
          <Button
            :variant="showCompare ? 'secondary' : 'outline'"
            size="sm"
            @click="showCompare = !showCompare; if (showCompare) loadCompare()"
          >
            Compare
          </Button>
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

      <div v-if="showNewBranch" class="flex items-center gap-2">
        <input
          v-model="newBranchName"
          type="text"
          placeholder="New branch name (e.g. feat/my-fix)…"
          @keydown.enter="checkoutBranch(newBranchName, true)"
          class="flex-1 h-7 px-2 rounded border border-border bg-background text-xs font-mono outline-none focus:border-primary"
        />
        <Button variant="default" size="sm" :disabled="busyAction || !newBranchName.trim()" @click="checkoutBranch(newBranchName, true)">
          Create & Checkout
        </Button>
      </div>

      <div v-if="showCompare" class="rounded border border-border bg-muted/20 p-2.5 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <span class="font-semibold text-foreground">
            Compare {{ branch || 'HEAD' }} vs {{ compareBase }} ({{ compareCommits.length }} commit(s) ahead)
          </span>
          <div class="flex items-center gap-1.5">
            <Button variant="outline" size="sm" @click="copyPrSummary">Copy PR Summary</Button>
            <Button variant="ghost" size="sm" @click="loadCompare">Refresh</Button>
          </div>
        </div>
        <div v-if="compareCommits.length" class="max-h-24 overflow-y-auto font-mono text-[11px] space-y-0.5">
          <div v-for="(c, i) in compareCommits" :key="i" class="text-foreground/90">{{ c }}</div>
        </div>
        <pre v-if="compareDiffStat" class="max-h-24 overflow-auto font-mono text-[10px] text-muted-foreground whitespace-pre-wrap">{{ compareDiffStat }}</pre>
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
                title="Stage file"
                @click="toggleStage(f.path, true)"
              >
                +
              </Button>
              <Button
                v-if="f.staged"
                variant="ghost"
                size="sm"
                :disabled="busyAction"
                title="Unstage file"
                @click="toggleStage(f.path, false)"
              >
                −
              </Button>
              <Button
                v-if="f.unstaged && confirmDiscardPath !== f.path"
                variant="ghost"
                size="sm"
                :disabled="busyAction"
                title="Discard unstaged changes"
                @click="confirmDiscardPath = f.path"
              >
                ↺
              </Button>
              <Button
                v-if="confirmDiscardPath === f.path"
                variant="destructive"
                size="sm"
                :disabled="busyAction"
                @click="discardFile(f)"
              >
                Discard?
              </Button>
            </div>
          </div>
        </div>

        <!-- Hunk & Unified Diff Preview -->
        <div class="md:col-span-3 max-h-72 overflow-auto rounded border border-border bg-background p-2.5 font-mono text-[11px] space-y-2">
          <template v-if="fileHunks.length">
            <div v-for="(hunk, hi) in fileHunks" :key="hi" class="rounded border border-border/70 bg-muted/10 overflow-hidden">
              <div class="flex items-center justify-between gap-2 px-2 py-1 bg-muted/40 border-b border-border/60">
                <span class="text-primary truncate">{{ hunk.header }}</span>
                <div class="flex items-center gap-1 shrink-0">
                  <Button v-if="!hunk.staged" variant="outline" size="sm" :disabled="busyAction" @click="applyHunk(hunk, 'stage')">
                    Stage Hunk
                  </Button>
                  <Button v-if="hunk.staged" variant="ghost" size="sm" :disabled="busyAction" @click="applyHunk(hunk, 'unstage')">
                    Unstage Hunk
                  </Button>
                  <Button v-if="!hunk.staged" variant="ghost" size="sm" :disabled="busyAction" @click="applyHunk(hunk, 'revert')">
                    Discard Hunk
                  </Button>
                </div>
              </div>
              <div class="p-2 whitespace-pre-wrap">
                <div
                  v-for="(line, li) in hunk.lines"
                  :key="li"
                  :class="
                    line.startsWith('+') && !line.startsWith('+++')
                      ? 'text-emerald-500'
                      : line.startsWith('-') && !line.startsWith('---')
                        ? 'text-red-400'
                        : 'text-muted-foreground'
                  "
                >
                  {{ line }}
                </div>
              </div>
            </div>
          </template>
          <template v-else-if="diffText">
            <div class="whitespace-pre-wrap">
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
          variant="ghost"
          size="sm"
          :disabled="busyAction"
          title="Generate conventional commit message from changes"
          @click="draftCommitMessage"
        >
          Draft
        </Button>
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
