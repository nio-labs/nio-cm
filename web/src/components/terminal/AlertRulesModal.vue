<script setup lang="ts">
import { ref } from 'vue'
import { useAlertStore } from '../../stores/alertStore'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

const emit = defineEmits<{
  (e: 'close'): void
}>()

const alertStore = useAlertStore()
const testing = ref(false)
const testStatus = ref('')
const testError = ref('')

async function handleRequestPermission() {
  await alertStore.requestDesktopPermission()
}

async function handleSendTest() {
  testing.value = true
  testStatus.value = ''
  testError.value = ''
  try {
    const res = await alertStore.sendTestAlert()
    if (res.ok) {
      testStatus.value = `Test alert sent (${res.delivery}).`
    } else {
      testError.value = res.error || 'Webhook delivery failed.'
    }
  } finally {
    testing.value = false
  }
}
</script>

<template>
  <AppModal
    title="Agent Alert Rules &amp; Webhooks"
    description="Get notified via Desktop Notifications or Slack / Discord webhooks when agents need input, finish, or error."
    max-width-class="max-w-2xl"
    @close="emit('close')"
  >
    <div class="flex flex-col gap-4">
      <!-- Trigger Rules -->
      <div class="rounded-lg border border-border bg-muted/20 p-3 flex flex-col gap-2.5">
        <span class="text-xs font-semibold text-foreground">Trigger Events</span>
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
          <label class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 py-2 text-xs text-foreground cursor-pointer">
            <input v-model="alertStore.config.events.needs_input" type="checkbox" class="rounded" />
            <span>Needs Input</span>
          </label>
          <label class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 py-2 text-xs text-foreground cursor-pointer">
            <input v-model="alertStore.config.events.done" type="checkbox" class="rounded" />
            <span>Completed (Done)</span>
          </label>
          <label class="flex items-center gap-2 rounded-md border border-border bg-background px-2.5 py-2 text-xs text-foreground cursor-pointer">
            <input v-model="alertStore.config.events.error" type="checkbox" class="rounded" />
            <span>Error / Non-Zero Exit</span>
          </label>
        </div>
        <label class="flex items-center gap-2 text-[11px] text-muted-foreground cursor-pointer pt-0.5">
          <input v-model="alertStore.config.notifyOnlyWhenBackground" type="checkbox" class="rounded" />
          <span>Only trigger alerts when this tab is in the background</span>
        </label>
      </div>

      <!-- Desktop Notifications -->
      <div class="rounded-lg border border-border bg-card p-3 flex items-center justify-between gap-3">
        <div class="flex flex-col gap-0.5">
          <div class="flex items-center gap-2">
            <span class="text-xs font-semibold text-foreground">Desktop Notifications</span>
            <Badge variant="outline" class="text-[10px]">
              {{ alertStore.desktopPermission }}
            </Badge>
          </div>
          <span class="text-[11px] text-muted-foreground">
            Show native OS/browser alerts for matching agent events.
          </span>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <Button
            v-if="alertStore.desktopPermission !== 'granted' && alertStore.desktopPermission !== 'unsupported'"
            variant="outline"
            size="sm"
            @click="handleRequestPermission"
            class="h-7 text-[11px]"
          >
            Enable Permission
          </Button>
          <label class="flex items-center gap-1.5 text-xs text-foreground cursor-pointer">
            <input v-model="alertStore.config.desktopEnabled" type="checkbox" class="rounded" />
            <span>Active</span>
          </label>
        </div>
      </div>

      <!-- Webhook Delivery -->
      <div class="rounded-lg border border-border bg-card p-3 flex flex-col gap-2.5">
        <div class="flex items-center justify-between">
          <span class="text-xs font-semibold text-foreground">Webhook Delivery (Slack / Discord / JSON)</span>
          <label class="flex items-center gap-1.5 text-xs text-foreground cursor-pointer">
            <input v-model="alertStore.config.webhookEnabled" type="checkbox" class="rounded" />
            <span>Enabled</span>
          </label>
        </div>

        <div class="flex flex-wrap items-end gap-2">
          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground w-32">
            <span>Format</span>
            <select
              v-model="alertStore.config.webhookFormat"
              class="h-8 rounded-md border border-border bg-background px-2 text-xs text-foreground"
            >
              <option value="slack">Slack</option>
              <option value="discord">Discord</option>
              <option value="generic">Generic JSON</option>
            </select>
          </label>

          <label class="flex flex-col gap-1 text-[11px] text-muted-foreground flex-1 min-w-[200px]">
            <span>Webhook URL</span>
            <input
              v-model="alertStore.config.webhookUrl"
              type="url"
              placeholder="https://hooks.slack.com/services/... or https://discord.com/api/webhooks/..."
              class="h-8 rounded-md border border-border bg-background px-2 text-xs font-mono text-foreground"
            />
          </label>

          <Button
            variant="outline"
            size="sm"
            :disabled="testing"
            @click="handleSendTest"
            class="h-8"
          >
            {{ testing ? 'Sending...' : 'Send Test' }}
          </Button>
        </div>

        <p v-if="testError" class="text-[11px] text-destructive">{{ testError }}</p>
        <p v-if="testStatus" class="text-[11px] text-emerald-500">{{ testStatus }}</p>
      </div>

      <!-- Recent Alerts Log -->
      <div class="flex items-center justify-between">
        <div class="flex items-center gap-2">
          <span class="text-xs font-semibold text-foreground">Recent Alerts</span>
          <Badge variant="outline" class="text-[10px] tabular-nums">{{ alertStore.history.length }}</Badge>
        </div>
        <Button
          v-if="alertStore.history.length > 0"
          variant="ghost"
          size="sm"
          @click="alertStore.clearHistory()"
          class="h-7 px-2 text-[11px]"
        >
          Clear
        </Button>
      </div>

      <div v-if="alertStore.history.length === 0" class="rounded-lg border border-dashed border-border py-5 px-4 text-center">
        <p class="text-[11px] text-muted-foreground">No alerts triggered yet in this session.</p>
      </div>

      <div v-else class="flex flex-col gap-1.5 max-h-48 overflow-y-auto pr-0.5">
        <div
          v-for="item in alertStore.history"
          :key="item.id"
          class="rounded-md border border-border bg-card px-2.5 py-1.5 flex items-center justify-between gap-2"
        >
          <div class="min-w-0">
            <div class="flex items-center gap-1.5">
              <Badge variant="outline" class="text-[9px] font-mono">{{ item.event }}</Badge>
              <span class="text-xs font-medium text-foreground truncate">{{ item.title }}</span>
            </div>
            <p class="text-[10px] text-muted-foreground truncate">
              {{ item.desk }} / {{ item.pane }} — {{ item.message }}
            </p>
          </div>
          <Badge variant="outline" class="text-[9px] shrink-0">{{ item.delivery }}</Badge>
        </div>
      </div>
    </div>
  </AppModal>
</template>
