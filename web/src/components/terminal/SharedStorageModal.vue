<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import { useWebSocket } from '../../composables/useWebSocket'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { FolderOpenIcon } from '@hugeicons/core-free-icons'

interface StorageEntry {
  name: string
  path: string
  is_dir: boolean
  size: number
  modified_ms: number
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()
const { sendCommand } = useWebSocket()

const selectedDeskId = ref('local')
const currentPath = ref('')
const entries = ref<StorageEntry[]>([])
const storageEnabled = ref(false)
const rootDir = ref('')
const activeHubName = ref('')
const loading = ref(false)
const uploading = ref(false)
const newFolderName = ref('')
const errorMsg = ref('')
const statusMsg = ref('')
const fileInput = ref<HTMLInputElement | null>(null)

const focusedPane = computed(() => {
  const id = gridStore.focusedPaneId
  return gridStore.activePanes.find((p) => p.id === id) || gridStore.activePanes[0] || null
})

const webdavUrl = computed(() => {
  return deskStore.deskHttpUrl(selectedDeskId.value, '/webdav')
})

async function loadStorage() {
  loading.value = true
  errorMsg.value = ''
  try {
    const cfgRes = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/storage/config'))
    const cfgData = await cfgRes.json()
    if (cfgData?.config) {
      storageEnabled.value = Boolean(cfgData.config.enabled)
      rootDir.value = cfgData.config.root_dir || ''
    }
    if (cfgData?.hub?.desk_name) {
      activeHubName.value = cfgData.hub.desk_name
    }

    if (!storageEnabled.value) {
      entries.value = []
      return
    }

    const params = new URLSearchParams()
    if (currentPath.value) params.set('path', currentPath.value)
    const res = await fetch(
      deskStore.deskHttpUrl(selectedDeskId.value, `/api/storage/list?${params.toString()}`)
    )
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to list shared storage'
      entries.value = []
      return
    }
    entries.value = Array.isArray(data.entries) ? data.entries : []
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to reach Desk storage API'
  } finally {
    loading.value = false
  }
}

async function saveConfig(enabled: boolean) {
  storageEnabled.value = enabled
  errorMsg.value = ''
  statusMsg.value = ''
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/storage/config'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        enabled,
        root_dir: rootDir.value.trim(),
      }),
    })
    const data = await res.json()
    if (data?.config) {
      storageEnabled.value = Boolean(data.config.enabled)
      rootDir.value = data.config.root_dir || ''
    }
    statusMsg.value = enabled ? 'Shared Desk Storage enabled.' : 'Shared Desk Storage disabled.'
    await loadStorage()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to update storage config'
  }
}

async function setAsActiveHub() {
  const desk = deskStore.getDesk(selectedDeskId.value)
  const hubBase = deskStore
    .deskHttpUrl(selectedDeskId.value, '')
    .split('?')[0]
    .replace(/\/$/, '')
  try {
    const res = await fetch(deskStore.deskHttpUrl('local', '/api/storage/hub'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        desk_id: desk.id,
        desk_name: desk.name,
        hub_url: desk.isLocal ? '' : hubBase,
        hub_token: desk.token || null,
      }),
    })
    const data = await res.json()
    if (data?.ok) {
      activeHubName.value = desk.name
      statusMsg.value = `Set ${desk.name} as the active Storage Hub for AI agents (storage_put / storage_get).`
    }
  } catch (err: any) {
    errorMsg.value = err?.message || 'Failed to set Storage Hub'
  }
}

async function createFolder() {
  const name = newFolderName.value.trim()
  if (!name) return
  const rel = currentPath.value ? `${currentPath.value}/${name}` : name
  try {
    const res = await fetch(deskStore.deskHttpUrl(selectedDeskId.value, '/api/storage/mkdir'), {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ path: rel }),
    })
    const data = await res.json()
    if (!data.ok) {
      errorMsg.value = data.error || 'Failed to create folder'
      return
    }
    newFolderName.value = ''
    await loadStorage()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Create folder failed'
  }
}

async function uploadFiles(files: FileList | null) {
  if (!files || files.length === 0) return
  uploading.value = true
  errorMsg.value = ''
  try {
    for (const file of Array.from(files)) {
      const rel = currentPath.value ? `${currentPath.value}/${file.name}` : file.name
      const url = deskStore.deskHttpUrl(
        selectedDeskId.value,
        `/api/storage/upload?path=${encodeURIComponent(rel)}`
      )
      await fetch(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/octet-stream' },
        body: file,
      })
    }
    statusMsg.value = `Uploaded ${files.length} file(s).`
    await loadStorage()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Upload failed'
  } finally {
    uploading.value = false
  }
}

function downloadEntry(entry: StorageEntry) {
  const url = deskStore.deskHttpUrl(
    selectedDeskId.value,
    `/api/storage/download?path=${encodeURIComponent(entry.path)}`
  )
  window.open(url, '_blank')
}

async function deleteEntry(entry: StorageEntry) {
  try {
    const url = deskStore.deskHttpUrl(
      selectedDeskId.value,
      `/api/storage?path=${encodeURIComponent(entry.path)}`
    )
    await fetch(url, { method: 'DELETE' })
    await loadStorage()
  } catch (_) {}
}

function sendPathToPane(entry: StorageEntry) {
  const pane = focusedPane.value
  if (!pane) return
  const fullOrRel = rootDir.value ? `${rootDir.value}/${entry.path}` : entry.path
  const quoted = fullOrRel.includes(' ') ? `"${fullOrRel}"` : fullOrRel
  sendCommand(
    'pty_write',
    { sessionId: pane.sessionId, data: `${quoted} ` },
    pane.deskId || 'local'
  )
  statusMsg.value = `Inserted path into Pane #${pane.sequenceId || 1}.`
}

function copyWebdavUrl() {
  navigator.clipboard?.writeText(webdavUrl.value)
  statusMsg.value = 'Copied WebDAV mount URL to clipboard.'
}

function goUp() {
  if (!currentPath.value) return
  const parts = currentPath.value.split('/')
  parts.pop()
  currentPath.value = parts.join('/')
  loadStorage()
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
}

onMounted(() => {
  loadStorage()
})
</script>

<template>
  <AppModal
    title="Shared Desk Storage"
    description="Designate a Storage Hub Desk &amp; mount or transfer large builds and files across Desks."
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <template #icon>
      <HugeiconsIcon :icon="FolderOpenIcon" class="w-4 h-4" />
    </template>

    <div class="space-y-4">
      <!-- Desk Selector & Hub Designation -->
      <div class="flex flex-wrap items-center gap-2">
        <select
          v-model="selectedDeskId"
          @change="currentPath = ''; loadStorage()"
          class="px-2.5 py-1.5 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary"
        >
          <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
            {{ d.name }} {{ d.isLocal ? '(This Machine)' : '' }}
          </option>
        </select>
        <Button variant="outline" size="sm" @click="setAsActiveHub">
          Set as Agent Storage Hub
        </Button>
        <Badge v-if="activeHubName" variant="secondary" class="text-[10px]">
          Hub: {{ activeHubName }}
        </Badge>
      </div>

      <!-- Enable & Root Path Config -->
      <div class="rounded-lg border border-border/70 bg-muted/40 p-3 space-y-2.5">
        <div class="flex items-center justify-between gap-2">
          <div>
            <p class="font-medium text-foreground text-xs">Share This Desk's Storage</p>
            <p class="text-[11px] text-muted-foreground">
              Opt-in (off by default). Exposes HTTP Storage API + WebDAV mount on this Desk.
            </p>
          </div>
          <label class="inline-flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              :checked="storageEnabled"
              @change="saveConfig(($event.target as HTMLInputElement).checked)"
              class="h-4 w-4 rounded border-border bg-background accent-primary"
            />
            <span class="text-xs font-medium">{{ storageEnabled ? 'Enabled' : 'Disabled' }}</span>
          </label>
        </div>

        <div class="flex items-center gap-2">
          <input
            v-model="rootDir"
            type="text"
            placeholder="Shared root folder (e.g. D:\NioShared or ~/nio-shared)"
            class="flex-1 px-2.5 py-1.5 rounded-md border border-border bg-background text-foreground text-xs font-mono outline-none focus:border-primary"
          />
          <Button variant="outline" size="sm" @click="saveConfig(storageEnabled)">Save Path</Button>
        </div>

        <div v-if="storageEnabled" class="flex items-center justify-between gap-2 pt-1 text-[11px] text-muted-foreground">
          <span class="truncate font-mono">WebDAV: {{ webdavUrl }}</span>
          <Button variant="ghost" size="sm" class="h-6 text-[10px] shrink-0" @click="copyWebdavUrl">
            Copy Mount URL
          </Button>
        </div>
      </div>

      <div v-if="errorMsg" class="text-[11px] text-destructive bg-destructive/10 border border-destructive/30 rounded-md px-3 py-2">
        {{ errorMsg }}
      </div>
      <div v-if="statusMsg" class="text-[11px] text-primary bg-primary/10 border border-primary/30 rounded-md px-3 py-2">
        {{ statusMsg }}
      </div>

      <!-- Browser Controls -->
      <div v-if="storageEnabled" class="space-y-3">
        <div class="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" :disabled="!currentPath" @click="goUp">Up</Button>
          <span class="text-xs font-mono text-muted-foreground flex-1 truncate">
            /{{ currentPath }}
          </span>
          <input
            v-model="newFolderName"
            type="text"
            placeholder="New folder…"
            class="w-32 px-2 py-1 rounded-md border border-border bg-background text-xs outline-none focus:border-primary"
            @keyup.enter="createFolder"
          />
          <Button variant="outline" size="sm" :disabled="!newFolderName.trim()" @click="createFolder">
            + Folder
          </Button>
          <input
            ref="fileInput"
            type="file"
            multiple
            class="hidden"
            @change="uploadFiles(($event.target as HTMLInputElement).files)"
          />
          <Button variant="default" size="sm" :disabled="uploading" @click="fileInput?.click()">
            {{ uploading ? 'Uploading…' : 'Upload Files' }}
          </Button>
        </div>

        <div
          class="max-h-64 overflow-y-auto rounded-lg border border-border/70 divide-y divide-border/50"
          @dragover.prevent
          @drop.prevent="uploadFiles($event.dataTransfer?.files || null)"
        >
          <div v-if="!loading && entries.length === 0" class="py-8 text-center text-xs text-muted-foreground">
            Folder is empty. Drag &amp; drop files here or click Upload Files.
          </div>

          <div
            v-for="item in entries"
            :key="item.path"
            class="flex items-center justify-between gap-2 px-3 py-2 hover:bg-muted/40"
          >
            <button
              type="button"
              class="flex items-center gap-2 min-w-0 flex-1 text-left"
              @click="item.is_dir ? (currentPath = item.path, loadStorage()) : downloadEntry(item)"
            >
              <span class="text-xs">{{ item.is_dir ? '📁' : '📄' }}</span>
              <span class="text-xs font-medium text-foreground truncate">{{ item.name }}</span>
            </button>
            <span class="text-[10px] text-muted-foreground tabular-nums shrink-0">
              {{ item.is_dir ? 'Folder' : formatSize(item.size) }}
            </span>
            <div class="flex items-center gap-1 shrink-0">
              <Button
                v-if="!item.is_dir"
                variant="ghost"
                size="sm"
                class="h-6 text-[10px]"
                @click="downloadEntry(item)"
              >
                Download
              </Button>
              <Button
                v-if="focusedPane"
                variant="ghost"
                size="sm"
                class="h-6 text-[10px]"
                @click="sendPathToPane(item)"
              >
                Use Path
              </Button>
              <Button
                variant="ghost"
                size="sm"
                class="h-6 text-[10px] text-muted-foreground hover:text-destructive"
                @click="deleteEntry(item)"
              >
                Delete
              </Button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <span class="mr-auto text-[10px] text-muted-foreground">MCP tools: storage_list, storage_put, storage_get</span>
      <Button variant="default" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
