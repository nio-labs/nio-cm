<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import Button from '../ui/Button.vue'
import {
  DocumentPlusIcon,
  FolderPlusIcon,
  ArrowPathIcon,
  XMarkIcon,
  PencilIcon,
  TrashIcon,
  ChevronRightIcon,
  ChevronDownIcon,
  FolderIcon,
  FolderOpenIcon,
  DocumentTextIcon,
} from '@heroicons/vue/24/outline'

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

const files = ref<string[]>([])
const filter = ref('')
const loading = ref(false)
const error = ref('')
const createMode = ref<'file' | 'dir' | null>(null)
const newPath = ref('')
const renamingPath = ref<string | null>(null)
const renameTarget = ref('')
const confirmDeletePath = ref<string | null>(null)
const expandedDirs = ref<Set<string>>(new Set())

function toggleDir(dirPath: string) {
  const next = new Set(expandedDirs.value)
  if (next.has(dirPath)) {
    next.delete(dirPath)
  } else {
    next.add(dirPath)
  }
  expandedDirs.value = next
}

async function loadTree() {
  loading.value = true
  error.value = ''
  try {
    const res = await fetch(
      deskStore.deskHttpUrl(
        activeDeskId.value,
        `/api/files/tree?cwd=${encodeURIComponent(activeCwd.value)}&limit=800`
      )
    )
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || `HTTP ${res.status}`
      files.value = []
      return
    }
    files.value = Array.isArray(data.files) ? data.files : []
  } catch (e: any) {
    error.value = e?.message || 'Failed to load file tree'
  } finally {
    loading.value = false
  }
}

const filteredFiles = computed(() => {
  const q = filter.value.trim().toLowerCase()
  if (!q) return files.value
  return files.value.filter((f) => f.toLowerCase().includes(q))
})

interface TreeNode {
  name: string
  path: string
  isDir: boolean
  children: Map<string, TreeNode>
}

interface FlatTreeRow {
  name: string
  path: string
  isDir: boolean
  depth: number
  expanded: boolean
}

const visibleRows = computed<FlatTreeRow[]>(() => {
  const root = new Map<string, TreeNode>()
  for (const rel of filteredFiles.value) {
    const parts = rel.split('/').filter(Boolean)
    let cursor = root
    let acc = ''
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i]
      acc = acc ? `${acc}/${part}` : part
      const isDir = i < parts.length - 1
      let node = cursor.get(part)
      if (!node) {
        node = { name: part, path: acc, isDir, children: new Map() }
        cursor.set(part, node)
      } else if (isDir && !node.isDir) {
        node.isDir = true
      }
      cursor = node.children
    }
  }

  const forceExpand = filter.value.trim().length > 0
  const rows: FlatTreeRow[] = []

  function walk(map: Map<string, TreeNode>, depth: number) {
    const sorted = Array.from(map.values()).sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1
      return a.name.localeCompare(b.name)
    })
    for (const node of sorted) {
      const expanded = node.isDir && (forceExpand || expandedDirs.value.has(node.path))
      rows.push({
        name: node.name,
        path: node.path,
        isDir: node.isDir,
        depth,
        expanded,
      })
      if (node.isDir && expanded) {
        walk(node.children, depth + 1)
      }
    }
  }

  walk(root, 0)
  return rows
})

function openFile(relPath: string) {
  const base = activeCwd.value.replace(/[\\/]+$/, '')
  const fullPath = base === '.' ? relPath : `${base}/${relPath}`
  window.dispatchEvent(
    new CustomEvent('nio:open-file', {
      detail: { path: fullPath, deskId: activeDeskId.value },
    })
  )
}

async function createEntry() {
  const target = newPath.value.trim()
  if (!target || !createMode.value) return
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/files/create'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        path: target,
        is_dir: createMode.value === 'dir',
        content: '',
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Create failed'
      return
    }
    const wasFile = createMode.value === 'file'
    createMode.value = null
    newPath.value = ''
    await loadTree()
    if (wasFile) openFile(target)
  } catch (e: any) {
    error.value = e?.message || 'Create failed'
  }
}

function startRename(relPath: string) {
  renamingPath.value = relPath
  renameTarget.value = relPath
}

async function submitRename() {
  if (!renamingPath.value || !renameTarget.value.trim()) return
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/files/rename'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        cwd: activeCwd.value,
        from: renamingPath.value,
        to: renameTarget.value.trim(),
      }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Rename failed'
      return
    }
    renamingPath.value = null
    renameTarget.value = ''
    await loadTree()
  } catch (e: any) {
    error.value = e?.message || 'Rename failed'
  }
}

async function deleteEntry(relPath: string) {
  error.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(activeDeskId.value, '/api/files/delete'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ cwd: activeCwd.value, path: relPath }),
    })
    const data = await res.json()
    if (!res.ok || !data?.ok) {
      error.value = data?.error || 'Delete failed'
      return
    }
    confirmDeletePath.value = null
    await loadTree()
  } catch (e: any) {
    error.value = e?.message || 'Delete failed'
  }
}

watch([activeDeskId, activeCwd], () => {
  loadTree()
})

onMounted(() => {
  loadTree()
})
</script>

<template>
  <aside class="w-64 shrink-0 border-r border-border bg-card/80 flex flex-col min-h-0 text-xs">
    <div class="px-2.5 py-2 border-b border-border flex items-center justify-between gap-1">
      <div class="min-w-0">
        <div class="font-semibold text-[11px] text-foreground truncate">Workspace Files</div>
        <div class="text-[10px] text-muted-foreground truncate">{{ deskStore.deskLabel(activeDeskId) }} · {{ activeCwd }}</div>
      </div>
      <div class="flex items-center gap-0.5 shrink-0">
        <button
          type="button"
          title="New File"
          @click="createMode = createMode === 'file' ? null : 'file'; newPath = ''"
          class="h-6 w-6 inline-flex items-center justify-center rounded hover:bg-muted text-muted-foreground hover:text-foreground transition-colors"
        >
          <DocumentPlusIcon class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          title="New Folder"
          @click="createMode = createMode === 'dir' ? null : 'dir'; newPath = ''"
          class="h-6 w-6 inline-flex items-center justify-center rounded hover:bg-muted text-muted-foreground hover:text-foreground transition-colors"
        >
          <FolderPlusIcon class="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          title="Refresh"
          :disabled="loading"
          @click="loadTree"
          class="h-6 w-6 inline-flex items-center justify-center rounded hover:bg-muted text-muted-foreground hover:text-foreground transition-colors disabled:opacity-40"
        >
          <ArrowPathIcon class="w-3.5 h-3.5" :class="loading ? 'animate-spin' : ''" />
        </button>
        <button
          type="button"
          title="Close Explorer"
          @click="emit('close')"
          class="h-6 w-6 inline-flex items-center justify-center rounded hover:bg-muted text-muted-foreground hover:text-foreground transition-colors"
        >
          <XMarkIcon class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>

    <div class="p-2 border-b border-border/60 space-y-1.5">
      <input
        v-model="filter"
        type="text"
        placeholder="Filter files…"
        class="w-full h-7 px-2 rounded border border-border bg-background font-mono text-[11px] outline-none focus:border-primary"
      />
      <div v-if="createMode" class="flex items-center gap-1">
        <input
          v-model="newPath"
          type="text"
          :placeholder="createMode === 'dir' ? 'folder/path' : 'src/new_file.ts'"
          @keydown.enter="createEntry"
          class="flex-1 h-7 px-2 rounded border border-primary/50 bg-background font-mono text-[11px] outline-none"
        />
        <Button variant="default" size="sm" @click="createEntry">Add</Button>
      </div>
      <div v-if="error" class="text-[10px] text-destructive">{{ error }}</div>
    </div>

    <div class="flex-1 overflow-y-auto p-1.5 space-y-0.5">
      <div v-if="!visibleRows.length && !loading" class="py-6 text-center text-[11px] text-muted-foreground">
        No files found.
      </div>
      <div
        v-for="node in visibleRows"
        :key="node.path"
        :style="{ paddingLeft: `${6 + node.depth * 14}px` }"
        class="group flex items-center justify-between gap-1 rounded pr-1.5 py-1 hover:bg-muted/70 transition-colors"
      >
        <template v-if="!node.isDir && renamingPath === node.path">
          <input
            v-model="renameTarget"
            type="text"
            @keydown.enter="submitRename"
            @keydown.esc="renamingPath = null"
            class="flex-1 h-6 px-1.5 rounded border border-primary bg-background font-mono text-[11px] outline-none"
          />
          <Button variant="default" size="sm" @click="submitRename">OK</Button>
        </template>
        <template v-else>
          <button
            type="button"
            @click="node.isDir ? toggleDir(node.path) : openFile(node.path)"
            class="min-w-0 flex-1 flex items-center gap-1.5 text-left font-mono text-[11px] truncate"
            :class="node.isDir ? 'text-foreground font-medium' : 'text-foreground/85'"
            :title="node.path"
          >
            <template v-if="node.isDir">
              <ChevronDownIcon v-if="node.expanded" class="w-3 h-3 shrink-0 text-muted-foreground" />
              <ChevronRightIcon v-else class="w-3 h-3 shrink-0 text-muted-foreground" />
              <FolderOpenIcon v-if="node.expanded" class="w-3.5 h-3.5 shrink-0 text-primary/80" />
              <FolderIcon v-else class="w-3.5 h-3.5 shrink-0 text-primary/80" />
            </template>
            <template v-else>
              <span class="w-3 shrink-0"></span>
              <DocumentTextIcon class="w-3.5 h-3.5 shrink-0 text-muted-foreground" />
            </template>
            <span class="truncate">{{ node.name }}</span>
          </button>
          <div v-if="!node.isDir" class="flex items-center gap-0.5 opacity-0 group-hover:opacity-100 shrink-0">
            <button
              type="button"
              class="p-1 rounded hover:bg-muted text-muted-foreground hover:text-foreground"
              title="Rename"
              @click.stop="startRename(node.path)"
            >
              <PencilIcon class="w-3 h-3" />
            </button>
            <button
              v-if="confirmDeletePath !== node.path"
              type="button"
              class="p-1 rounded hover:bg-muted text-muted-foreground hover:text-destructive"
              title="Delete"
              @click.stop="confirmDeletePath = node.path"
            >
              <TrashIcon class="w-3 h-3" />
            </button>
            <button
              v-else
              type="button"
              class="px-1 text-[10px] text-destructive font-semibold"
              @click.stop="deleteEntry(node.path)"
            >
              Del?
            </button>
          </div>
        </template>
      </div>
    </div>
  </aside>
</template>
