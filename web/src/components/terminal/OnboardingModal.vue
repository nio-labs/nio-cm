<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import { useGridStore } from '../../stores/gridStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

interface DoctorCheck {
  name: string
  ok: boolean
  detail?: string
}

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const gridStore = useGridStore()

const loading = ref(false)
const checks = ref<DoctorCheck[]>([])
const agents = ref<
  Array<{ id?: string; label?: string; name?: string; installed: boolean; ready?: boolean; status?: string }>
>([])

async function runReadiness() {
  loading.value = true
  try {
    const [docRes, agRes] = await Promise.all([
      fetch(deskStore.deskHttpUrl('local', '/api/doctor')).catch(() => null),
      fetch(deskStore.deskHttpUrl('local', '/api/agents/status')).catch(() => null),
    ])
    if (docRes?.ok) {
      const d = await docRes.json()
      checks.value = Array.isArray(d.checks) ? d.checks : []
    }
    if (agRes?.ok) {
      const a = await agRes.json()
      agents.value = Array.isArray(a.agents) ? a.agents : []
    }
  } finally {
    loading.value = false
  }
}

function applyTemplate(kind: 'solo' | 'fullstack' | 'grid2x2') {
  if (kind === 'solo') {
    gridStore.applyQuickPreset('1+1')
  } else if (kind === 'fullstack') {
    gridStore.applyQuickPreset('1+2')
  } else {
    gridStore.applyQuickPreset('2x2')
  }
  try {
    localStorage.setItem('niocm_onboarding_done', '1')
  } catch {
    // ignore
  }
  emit('close')
}

onMounted(() => {
  runReadiness()
})
</script>

<template>
  <AppModal
    title="Quick-Start & Desk Readiness"
    subtitle="Verify your local environment and launch a starter workspace in one click"
    maxWidthClass="max-w-2xl"
    @close="emit('close')"
  >
    <div class="space-y-4 text-xs">
      <!-- Starter Workspace Templates -->
      <div class="space-y-2">
        <h3 class="font-semibold text-foreground">1-Click Starter Workspaces</h3>
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
          <button
            type="button"
            @click="applyTemplate('solo')"
            class="rounded-lg border border-border bg-muted/20 hover:border-primary/50 hover:bg-muted/50 p-3 text-left space-y-1 transition-colors"
          >
            <div class="font-semibold text-foreground">Solo Agent + Shell</div>
            <div class="text-[11px] text-muted-foreground">1+1 split with AI agent & dev terminal</div>
          </button>
          <button
            type="button"
            @click="applyTemplate('fullstack')"
            class="rounded-lg border border-border bg-muted/20 hover:border-primary/50 hover:bg-muted/50 p-3 text-left space-y-1 transition-colors"
          >
            <div class="font-semibold text-foreground">Full-Stack Focus</div>
            <div class="text-[11px] text-muted-foreground">1+2 layout for agent, backend & tests</div>
          </button>
          <button
            type="button"
            @click="applyTemplate('grid2x2')"
            class="rounded-lg border border-border bg-muted/20 hover:border-primary/50 hover:bg-muted/50 p-3 text-left space-y-1 transition-colors"
          >
            <div class="font-semibold text-foreground">2x2 Command Grid</div>
            <div class="text-[11px] text-muted-foreground">4 panes for multi-agent or multi-desk work</div>
          </button>
        </div>
      </div>

      <!-- System Readiness -->
      <div class="space-y-2 border-t border-border pt-3">
        <div class="flex items-center justify-between">
          <h3 class="font-semibold text-foreground">Environment & Agent Readiness</h3>
          <Button variant="ghost" size="sm" :disabled="loading" @click="runReadiness">
            {{ loading ? 'Checking…' : 'Re-check' }}
          </Button>
        </div>

        <div v-if="agents.length" class="flex flex-wrap gap-1.5">
          <Badge
            v-for="ag in agents"
            :key="ag.id || ag.label || ag.name"
            :variant="ag.ready ? 'default' : 'outline'"
            class="text-[10px]"
          >
            {{ ag.label || ag.name || ag.id }}:
            {{ ag.ready ? 'Ready' : ag.installed ? 'Needs Auth' : 'Not installed' }}
          </Badge>
        </div>

        <div v-if="checks.length" class="max-h-40 overflow-y-auto space-y-1">
          <div
            v-for="c in checks"
            :key="c.name"
            class="flex items-center justify-between gap-2 rounded border border-border/60 bg-muted/15 px-2.5 py-1"
          >
            <span class="font-medium text-foreground">{{ c.name }}</span>
            <span :class="c.ok ? 'text-emerald-500' : 'text-amber-500'" class="text-[11px]">
              {{ c.ok ? 'OK' : c.detail || 'Attention' }}
            </span>
          </div>
        </div>
        <div v-else-if="!loading" class="text-[11px] text-muted-foreground">
          Connect to local Desk daemon to view live system diagnostics.
        </div>
      </div>
    </div>

    <template #footer>
      <Button variant="ghost" size="sm" @click="emit('close')">Close</Button>
    </template>
  </AppModal>
</template>
