<script setup lang="ts">
import { computed, ref } from 'vue'
import { useGridStore } from '../../stores/gridStore'
import { useSessionStore, MAX_WORKSPACES } from '../../stores/sessionStore'
import { useProfileStore } from '../../stores/profileStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Delete02Icon } from '@hugeicons/core-free-icons'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const gridStore = useGridStore()
const sessionStore = useSessionStore()
const profileStore = useProfileStore()

const profileName = ref('')
const profileDesc = ref('')
const errorMsg = ref('')
const statusMsg = ref('')

const canCreateWorkspace = computed(() => sessionStore.sessions.length < MAX_WORKSPACES)

function handleSaveCurrent() {
  errorMsg.value = ''
  statusMsg.value = ''
  if (gridStore.activePanes.length === 0) {
    errorMsg.value = 'Open at least 1 pane before saving a layout profile.'
    return
  }
  const name = profileName.value.trim() || `${sessionStore.activeSession.name} Layout`
  const saved = profileStore.saveCurrentLayout(name, profileDesc.value)
  if (!saved) {
    errorMsg.value = 'Failed to save layout profile.'
    return
  }
  profileName.value = ''
  profileDesc.value = ''
  statusMsg.value = `Saved profile "${saved.name}" (${saved.panes.length} panes).`
}

async function handleApply(id: string, mode: 'replace' | 'new_workspace') {
  errorMsg.value = ''
  statusMsg.value = ''
  const res = await profileStore.applyProfile(id, mode)
  if (!res.ok) {
    errorMsg.value = res.error || 'Failed to apply layout profile.'
    return
  }
  emit('close')
}
</script>

<template>
  <AppModal
    title="Saved Desk Workspaces & Layout Profiles"
    description="Save your current multi-pane grid & Desk layout, or launch a preset in 1 click."
    max-width-class="max-w-2xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Save Current Layout -->
      <div class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-2">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-foreground">Save Current Workspace Layout</span>
          <Badge variant="outline" class="text-[10px] tabular-nums">
            {{ gridStore.activePanes.length }} panes
          </Badge>
        </div>

        <div class="flex flex-wrap items-end gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[160px]">
            <span>Profile Name</span>
            <input
              v-model="profileName"
              type="text"
              placeholder="e.g. Fullstack Dev + NioAI"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            />
          </label>
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[160px]">
            <span>Description (optional)</span>
            <input
              v-model="profileDesc"
              type="text"
              placeholder="e.g. API server + frontend + Codex"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            />
          </label>
          <Button
            size="sm"
            :disabled="gridStore.activePanes.length === 0"
            @click="handleSaveCurrent"
            class="h-8"
          >
            Save Layout
          </Button>
        </div>

        <p v-if="errorMsg" class="text-[11px] text-destructive">{{ errorMsg }}</p>
        <p v-if="statusMsg" class="text-[11px] text-emerald-500">{{ statusMsg }}</p>
      </div>

      <!-- Profiles List -->
      <div class="flex flex-col gap-2 max-h-80 overflow-y-auto pr-0.5">
        <div
          v-for="prof in profileStore.allProfiles"
          :key="prof.id"
          class="rounded-lg border border-border bg-card px-3 py-2.5 flex flex-col gap-2"
        >
          <div class="flex items-start justify-between gap-2">
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="text-xs font-semibold text-foreground truncate">{{ prof.name }}</span>
                <Badge v-if="prof.builtin" variant="outline" class="text-[9px]">Preset</Badge>
                <Badge variant="outline" class="text-[10px] tabular-nums">
                  {{ prof.panes.length }} panes
                </Badge>
              </div>
              <p v-if="prof.description" class="text-[11px] text-muted-foreground mt-0.5">
                {{ prof.description }}
              </p>
            </div>

            <div class="flex items-center gap-1.5 shrink-0">
              <Button
                v-if="canCreateWorkspace"
                variant="outline"
                size="sm"
                @click="handleApply(prof.id, 'new_workspace')"
                class="h-7 px-2 text-[11px]"
                title="Open in a new workspace tab"
              >
                New Tab
              </Button>
              <Button
                size="sm"
                @click="handleApply(prof.id, 'replace')"
                class="h-7 px-2 text-[11px]"
                title="Replace panes in current workspace"
              >
                Apply
              </Button>
              <Button
                v-if="!prof.builtin"
                variant="ghost"
                size="icon"
                @click="profileStore.deleteProfile(prof.id)"
                class="h-7 w-7 text-muted-foreground hover:text-destructive"
                title="Delete profile"
              >
                <HugeiconsIcon :icon="Delete02Icon" class="w-3.5 h-3.5" />
              </Button>
            </div>
          </div>

          <div class="flex flex-wrap gap-1">
            <span
              v-for="(p, idx) in prof.panes"
              :key="`${prof.id}-p-${idx}`"
              class="inline-flex items-center gap-1 rounded bg-muted/60 px-1.5 py-0.5 text-[10px] font-mono text-muted-foreground"
            >
              <span>{{ p.title }}</span>
              <span class="opacity-60">({{ p.shell }}@{{ p.deskId || 'local' }})</span>
            </span>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
