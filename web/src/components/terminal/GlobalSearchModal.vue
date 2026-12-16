<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface SearchMatch {
  path: string
  line: number
  column: number
  text: string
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
const activeCwd = computed(() => focusedPane.value?.cwd || '.')

const query = ref('')
const replaceWith = ref('')
const showReplace = ref(false)
const caseSensitive = ref(false)
const wholeWord = ref(false)
const includeGlob = ref('')
const excludeGlob = ref('')
const loading = ref(false)
const replacing = ref(false)
const replaceMsg = ref('')
const matches = ref<SearchMatch[]>([])
const error = ref('')
const inputEl = ref<HTMLInputElement | null>(null)

async function runSearch() {
  const q = query.value.trim()
  if (!q) {
    matches.value = []
    return
  }
  loading.value = true
  error.value = ''
  replaceMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/files/search'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        query: q,
        case_sensitive: caseSensitive.value,
        whole_word: wholeWord.value,
        include_glob: includeGlob.value.trim() || undefined,
        exclude_glob: excludeGlob.value.trim() || undefined,
        limit: 150,
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      matches.value = []
      return
    }
    matches.value = Array.isArray(data.matches) ? data.matches : []
  } catch (e: any) {
    error.value = e?.message || 'Search failed'
  } finally {
    loading.value = false
  }
}

async function runReplace(dryRun: boolean) {
  const q = query.value.trim()
  if (!q) return
  replacing.value = true
  error.value = ''
  replaceMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/files/replace'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        query: q,
        replace_with: replaceWith.value,
        case_sensitive: caseSensitive.value,
        whole_word: wholeWord.value,
        include_glob: includeGlob.value.trim() || undefined,
        exclude_glob: excludeGlob.value.trim() || undefined,
        dry_run: dryRun,
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `Replace failed (HTTP ${res.status})`
      return
    }
    replaceMsg.value = dryRun
      ? `Preview: ${data.total_replacements} occurrence(s) in ${data.files_changed} file(s)`
      : `Replaced ${data.total_replacements} occurrence(s) in ${data.files_changed} file(s)`
    if (!dryRun) {
      await runSearch()
    }
  } catch (e: any) {
    error.value = e?.message || 'Replace failed'
  } finally {
    replacing.value = false
  }
}

function openMatch(m: SearchMatch) {
  const base = activeCwd.value.replace(/[\\/]+$/, '')
  const fullPath = base === '.' ? m.path : `${base}/${m.path}`
  window.dispatchEvent(
    new CustomEvent('nio:open-file', {
      detail: { path: fullPath, deskId: activeDeskId.value, line: m.line },
    })
  )
  emit('close')
}

onMounted(async () => {
  await nextTick()
  inputEl.value?.focus()
})
</script>

<template>
  <AppModal
    title="Global Code Search (Ctrl+Shift+F)"
    :subtitle="`Searching ${activeCwd} on ${deskStore.deskLabel(activeDeskId)}`"
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <div class="space-y-2.5 text-xs">
      <div class="flex items-center gap-2">
        <input
          ref="inputEl"
          v-model="query"
          type="text"
          placeholder="Search text across workspace files…"
          @keydown.enter="runSearch"
          class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background font-mono text-xs outline-none focus:border-primary"
        />
        <label class="flex items-center gap-1 text-[11px] text-muted-foreground cursor-pointer shrink-0" title="Case sensitive">
          <input v-model="caseSensitive" type="checkbox" class="accent-primary" />
          <span>Aa</span>
        </label>
        <label class="flex items-center gap-1 text-[11px] text-muted-foreground cursor-pointer shrink-0" title="Whole word">
          <input v-model="wholeWord" type="checkbox" class="accent-primary" />
          <span>\b</span>
        </label>
        <Button variant="ghost" size="sm" @click="showReplace = !showReplace">Replace</Button>
        <Button variant="default" size="sm" :disabled="loading || !query.trim()" @click="runSearch">
          {{ loading ? 'Searching…' : 'Search' }}
        </Button>
      </div>

      <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <input
          v-model="includeGlob"
          type="text"
          placeholder="Include glob (e.g. *.ts, *.rs)"
          class="h-7 px-2 rounded border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
        />
        <input
          v-model="excludeGlob"
          type="text"
          placeholder="Exclude glob (e.g. *.lock, dist/*)"
          class="h-7 px-2 rounded border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
        />
      </div>

      <div v-if="showReplace" class="flex items-center gap-2">
        <input
          v-model="replaceWith"
          type="text"
          placeholder="Replace with…"
          class="flex-1 h-8 px-2.5 rounded-md border border-border bg-background font-mono text-xs outline-none focus:border-primary"
        />
        <Button variant="outline" size="sm" :disabled="replacing || !query.trim()" @click="runReplace(true)">
          Preview
        </Button>
        <Button variant="destructive" size="sm" :disabled="replacing || !query.trim()" @click="runReplace(false)">
          Replace All
        </Button>
      </div>

      <div v-if="replaceMsg" class="text-[11px] text-emerald-500">{{ replaceMsg }}</div>
      <div v-if="error" class="text-[11px] text-destructive">{{ error }}</div>

      <div class="max-h-80 overflow-y-auto space-y-1">
        <div v-if="!matches.length && !loading" class="py-6 text-center text-muted-foreground">
          Enter a query and press Enter to search workspace files.
        </div>
        <button
          v-for="(m, idx) in matches"
          :key="`${m.path}:${m.line}:${idx}`"
          type="button"
          @click="openMatch(m)"
          class="w-full text-left rounded border border-border/60 bg-muted/20 hover:bg-muted/60 px-2.5 py-1.5 space-y-0.5 transition-colors"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="font-mono font-medium text-primary truncate">{{ m.path }}</span>
            <Badge variant="outline" class="text-[9px] shrink-0">L{{ m.line }}:{{ m.column }}</Badge>
          </div>
          <div class="font-mono text-[11px] text-foreground truncate">{{ m.text }}</div>
        </button>
      </div>
    </div>

    <template #footer>
      <span class="text-[11px] text-muted-foreground mr-auto">{{ matches.length }} match(es)</span>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
