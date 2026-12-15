<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useCheckpointStore } from '../../stores/checkpointStore'
import { useDeskStore } from '../../stores/deskStore'
import { useSessionStore } from '../../stores/sessionStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const checkpointStore = useCheckpointStore()
const deskStore = useDeskStore()
const sessionStore = useSessionStore()

const cwd = ref(sessionStore.activeSession?.cwd || '~')
const deskId = ref('local')
const label = ref('')

onMounted(() => {
  void checkpointStore.loadCheckpoints(cwd.value, deskId.value)
})

async function handleCreate() {
  const created = await checkpointStore.createCheckpoint(cwd.value, label.value, deskId.value)
  if (created) {
    label.value = ''
  }
}

function formatTime(ms: number): string {
  if (!ms) return ''
  return new Date(ms).toLocaleTimeString()
}
</script>

<template>
  <AppModal
    title="Instant Agent Checkpoints & Rollback"
    description="Snapshot your working tree (refs/niocm/checkpoints) before an agent runs and restore in 1 second."
    maxWidth="3xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-3">
      <div class="grid grid-cols-1 sm:grid-cols-4 gap-2">
        <input
          v-model="cwd"
          placeholder="~/project"
          class="h-8 rounded-md border border-border bg-background px-2.5 text-xs font-mono text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
        />
        <select
          v-model="deskId"
          @change="checkpointStore.loadCheckpoints(cwd, deskId)"
          class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
        >
          <option v-for="d in deskStore.desks" :key="d.id" :value="d.id">
            {{ d.name || d.id }}
          </option>
        </select>
        <input
          v-model="label"
          placeholder="Checkpoint label (optional)"
          class="h-8 rounded-md border border-border bg-background px-2.5 text-xs text-foreground focus:outline-none focus:ring-1 focus:ring-primary"
        />
        <Button size="sm" class="h-8 text-xs" :disabled="checkpointStore.creating" @click="handleCreate">
          {{ checkpointStore.creating ? 'Saving...' : 'Snapshot Now' }}
        </Button>
      </div>

      <p v-if="checkpointStore.errorMsg" class="text-[11px] text-destructive">{{ checkpointStore.errorMsg }}</p>
      <p v-else-if="checkpointStore.statusMsg" class="text-[11px] text-emerald-500">{{ checkpointStore.statusMsg }}</p>

      <div class="flex items-center justify-between">
        <span class="text-[11px] font-medium text-muted-foreground">
          {{ checkpointStore.checkpoints.length }} checkpoint(s)
        </span>
        <Button
          variant="ghost"
          size="sm"
          class="h-6 text-[11px]"
          :disabled="checkpointStore.loading"
          @click="checkpointStore.loadCheckpoints(cwd, deskId)"
        >
          {{ checkpointStore.loading ? 'Loading...' : 'Refresh ↻' }}
        </Button>
      </div>

      <div
        v-if="checkpointStore.checkpoints.length === 0"
        class="rounded-lg border border-dashed border-border py-8 text-center text-xs text-muted-foreground"
      >
        No checkpoints yet for this workspace. Click <strong>Snapshot Now</strong> before running an agent.
      </div>

      <div v-else class="flex flex-col gap-1.5 max-h-80 overflow-y-auto">
        <div
          v-for="cp in checkpointStore.checkpoints"
          :key="cp.id"
          class="rounded-md border border-border bg-card px-3 py-2 flex items-center justify-between gap-2"
        >
          <div class="min-w-0 flex flex-col gap-0.5">
            <div class="flex items-center gap-2">
              <span class="text-xs font-semibold text-foreground truncate">{{ cp.label }}</span>
              <Badge variant="outline" class="text-[10px] font-mono shrink-0">
                {{ cp.commit.slice(0, 7) }}
              </Badge>
              <span class="text-[10px] text-muted-foreground shrink-0">{{ formatTime(cp.created_at_ms) }}</span>
            </div>
            <span class="text-[10px] font-mono text-muted-foreground truncate">{{ cp.cwd }}</span>
          </div>

          <div class="flex items-center gap-1.5 shrink-0">
            <Button
              variant="outline"
              size="sm"
              class="h-7 text-[11px]"
              :disabled="checkpointStore.restoringId === cp.id"
              @click="checkpointStore.restoreCheckpoint(cp.id, cp.cwd, deskId)"
            >
              {{ checkpointStore.restoringId === cp.id ? 'Restoring...' : 'Restore ↺' }}
            </Button>
            <Button
              variant="ghost"
              size="sm"
              class="h-7 text-[11px] text-destructive"
              @click="checkpointStore.deleteCheckpoint(cp.id, deskId)"
            >
              Delete
            </Button>
          </div>
        </div>
      </div>
    </div>
  </AppModal>
</template>
