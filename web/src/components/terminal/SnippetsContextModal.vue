<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Robot01Icon } from '@hugeicons/core-free-icons'

interface SnippetItem {
  id: string
  trigger: string
  title: string
  kind: 'prompt' | 'shell'
  content: string
  tags: string[]
}

const props = defineProps<{
  initialTab?: 'snippets' | 'context'
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const ws = useWebSocket()

const activeTab = ref<'snippets' | 'context'>(props.initialTab || 'snippets')
const selectedDeskId = ref('local')
const errorMsg = ref('')
const statusMsg = ref('')

const focusedPane = computed(() => {
  const id = gridStore.focusedPaneId
  return gridStore.activePanes.find((p) => p.id === id) || gridStore.activePanes[0] || null
})

// Snippets state
const snippets = ref<SnippetItem[]>([])
const snipTrigger = ref('')
const snipTitle = ref('')
const snipKind = ref<'prompt' | 'shell'>('prompt')
const snipContent = ref('')

async function loadSnippets() {
  errorMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/snippets'))
    const data = await res.json()
    if (data?.ok) snippets.value = data.snippets || []
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to load snippets'
  }
}

async function saveSnippet() {
  if (!snipTitle.value.trim() || !snipContent.value.trim()) return
  errorMsg.value = ''
  const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/snippets'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      trigger: snipTrigger.value.trim(),
      title: snipTitle.value.trim(),
      kind: snipKind.value,
      content: snipContent.value.trim(),
    }),
  })
  const data = await res.json()
  if (data?.ok) {
    snipTrigger.value = ''
    snipTitle.value = ''
    snipContent.value = ''
    statusMsg.value = 'Snippet saved.'
    await loadSnippets()
  } else {
    errorMsg.value = data?.error || 'Failed to save snippet'
  }
}

async function deleteSnippet(id: string) {
  await fetch(
    deskStore.deskHttpUrl(selectedDeskId.value, `/api/snippets/${encodeURIComponent(id)}`),
    { method: 'DELETE' }
  )
  await loadSnippets()
}

function insertSnippet(s: SnippetItem, submit = false) {
  const pane = focusedPane.value
  if (!pane) {
    errorMsg.value = 'No active pane to insert into.'
    return
  }
  const payload = submit ? `${s.content}\r` : s.content
  ws.sendCommand(
    'pty_write',
    { sessionId: pane.sessionId, data: payload },
    pane.deskId || 'local'
  )
  emit('close')
}

// AGENTS.md Context Sync state
const ctxCwd = ref(focusedPane.value?.cwd && focusedPane.value.cwd !== '~' ? focusedPane.value.cwd : '')
const ctxIncludeMemories = ref(true)
const ctxWriteClaude = ref(true)
const ctxExtraNotes = ref('')
const ctxPreview = ref('')
const ctxLoading = ref(false)

async function loadExistingContext() {
  if (!ctxCwd.value.trim()) return
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(selectedDeskId.value, `/api/context/read?cwd=${encodeURIComponent(ctxCwd.value.trim())}`)
    )
    const data = await res.json()
    if (data?.ok && data.exists) {
      ctxPreview.value = data.content
    }
  } catch (_) {}
}

async function generateContext(write: boolean) {
  if (!ctxCwd.value.trim()) {
    errorMsg.value = 'Enter a repository folder path.'
    return
  }
  ctxLoading.value = true
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/context/generate'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: ctxCwd.value.trim(),
        include_memories: ctxIncludeMemories.value,
        write,
        write_claude_md: ctxWriteClaude.value,
        extra_notes: ctxExtraNotes.value.trim() || undefined,
      }),
    })
    const data = await res.json()
    if (!data?.ok) {
      errorMsg.value = data?.error || 'Context generation failed'
      return
    }
    ctxPreview.value = data.markdown
    if (write) {
      statusMsg.value = data.claude_path
        ? `Synced AGENTS.md & CLAUDE.md in ${ctxCwd.value.trim()}`
        : `Synced AGENTS.md in ${ctxCwd.value.trim()}`
    } else {
      statusMsg.value = 'Generated preview (not written yet).'
    }
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to generate context'
  } finally {
    ctxLoading.value = false
  }
}

onMounted(() => {
  loadSnippets()
  if (ctxCwd.value) loadExistingContext()
})
</script>

<template>
  <AppModal
    title="Snippets &amp; Shared AGENTS.md Context"
    description="Reusable AI/shell runbooks and unified project context across all coding agents."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="Robot01Icon" class="w-4 h-4" />
    </template>

    <div class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-1 rounded-lg bg-muted/60 p-1 text-[11px]">
          <button
            v-for="tab in [
              { id: 'snippets', label: 'Prompt & Snippet Library' },
              { id: 'context', label: 'AGENTS.md Context Sync' },
            ]"
            :key="tab.id"
            type="button"
            @click="activeTab = tab.id as any; errorMsg = ''; statusMsg = ''"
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
          @change="activeTab === 'snippets' ? loadSnippets() : loadExistingContext()"
          class="px-2.5 py-1 rounded-md border border-border bg-background text-foreground text-xs outline-none"
        >
          <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">{{ d.name }}</option>
        </select>
      </div>

      <div v-if="errorMsg" class="text-[11px] text-destructive bg-destructive/10 border border-destructive/30 rounded-md px-3 py-2">{{ errorMsg }}</div>
      <div v-if="statusMsg" class="text-[11px] text-primary bg-primary/10 border border-primary/30 rounded-md px-3 py-2">{{ statusMsg }}</div>

      <!-- Tab 1: Prompt & Snippet Library -->
      <div v-if="activeTab === 'snippets'" class="space-y-3">
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
          <input v-model="snipTrigger" type="text" placeholder="/trigger (e.g. /review)" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none" />
          <input v-model="snipTitle" type="text" placeholder="Title" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none" />
          <select v-model="snipKind" class="px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none">
            <option value="prompt">AI Prompt</option>
            <option value="shell">Shell Runbook</option>
          </select>
        </div>
        <div class="flex items-start gap-2">
          <textarea
            v-model="snipContent"
            rows="2"
            placeholder="Prompt or command text…"
            class="flex-1 p-2 rounded-md border border-border bg-background text-xs font-mono outline-none"
          ></textarea>
          <Button variant="default" size="sm" :disabled="!snipTitle.trim() || !snipContent.trim()" @click="saveSnippet">Save</Button>
        </div>

        <div class="max-h-60 overflow-y-auto rounded-lg border border-border/70 divide-y divide-border/50">
          <div v-for="s in snippets" :key="s.id" class="p-2.5 space-y-1.5 hover:bg-muted/30">
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 min-w-0">
                <code class="px-1.5 py-0.5 rounded bg-primary/10 text-primary text-[10px] font-mono">{{ s.trigger }}</code>
                <span class="text-xs font-medium truncate">{{ s.title }}</span>
                <Badge variant="outline" class="text-[9px]">{{ s.kind }}</Badge>
              </div>
              <div class="flex items-center gap-1 shrink-0">
                <Button variant="outline" size="sm" class="h-6 text-[10px]" :disabled="!focusedPane" @click="insertSnippet(s, false)">Insert</Button>
                <Button variant="default" size="sm" class="h-6 text-[10px]" :disabled="!focusedPane" @click="insertSnippet(s, true)">Run</Button>
                <Button variant="ghost" size="sm" class="h-6 text-[10px] text-destructive" @click="deleteSnippet(s.id)">Delete</Button>
              </div>
            </div>
            <p class="text-[11px] font-mono text-muted-foreground line-clamp-2">{{ s.content }}</p>
          </div>
        </div>
      </div>

      <!-- Tab 2: AGENTS.md Context Sync -->
      <div v-else class="space-y-3">
        <div class="flex items-center gap-2">
          <input
            v-model="ctxCwd"
            type="text"
            placeholder="Repo folder (e.g. D:\nio-labs\nio-cm)"
            class="flex-1 px-2.5 py-1.5 rounded-md border border-border bg-background text-xs font-mono outline-none"
          />
          <Button variant="outline" size="sm" :disabled="ctxLoading" @click="generateContext(false)">Preview</Button>
          <Button variant="default" size="sm" :disabled="ctxLoading" @click="generateContext(true)">Sync AGENTS.md</Button>
        </div>

        <div class="flex flex-wrap items-center gap-4 text-[11px]">
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input type="checkbox" v-model="ctxIncludeMemories" class="accent-primary" />
            <span>Include NioDB Desk Memories</span>
          </label>
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input type="checkbox" v-model="ctxWriteClaude" class="accent-primary" />
            <span>Also mirror to CLAUDE.md</span>
          </label>
        </div>

        <input
          v-model="ctxExtraNotes"
          type="text"
          placeholder="Optional team/agent conventions (e.g. Always run cargo test & pnpm build)"
          class="w-full px-2.5 py-1.5 rounded-md border border-border bg-background text-xs outline-none"
        />

        <textarea
          v-model="ctxPreview"
          rows="9"
          readonly
          placeholder="Click Preview or Sync AGENTS.md to generate unified project context…"
          class="w-full p-2.5 rounded-md border border-border bg-muted/20 text-[11px] font-mono outline-none"
        ></textarea>
      </div>
    </div>

    <template #footer>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
