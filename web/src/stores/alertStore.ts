import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { useWebSocket } from '../composables/useWebSocket'
import { useDeskStore } from './deskStore'

export type AlertEventKind = 'needs_input' | 'done' | 'error'
export type WebhookFormat = 'slack' | 'discord' | 'generic'

export interface AlertRuleConfig {
  desktopEnabled: boolean
  webhookEnabled: boolean
  webhookFormat: WebhookFormat
  webhookUrl: string
  notifyOnlyWhenBackground: boolean
  events: Record<AlertEventKind, boolean>
}

export interface AlertLogEntry {
  id: string
  event: AlertEventKind | 'test'
  title: string
  message: string
  pane: string
  desk: string
  timestamp: number
  delivery: string
}

const STORAGE_KEY = 'niocm_alert_rules'

const DEFAULT_CONFIG: AlertRuleConfig = {
  desktopEnabled: false,
  webhookEnabled: false,
  webhookFormat: 'slack',
  webhookUrl: '',
  notifyOnlyWhenBackground: false,
  events: {
    needs_input: true,
    done: false,
    error: true,
  },
}

export const useAlertStore = defineStore('alerts', () => {
  const ws = useWebSocket()
  const deskStore = useDeskStore()
  const config = ref<AlertRuleConfig>({
    ...DEFAULT_CONFIG,
    events: { ...DEFAULT_CONFIG.events },
  })
  const history = ref<AlertLogEntry[]>([])
  const lastNotifiedAt = new Map<string, number>()

  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const parsed = JSON.parse(raw)
      if (parsed && typeof parsed === 'object') {
        config.value = {
          ...DEFAULT_CONFIG,
          ...parsed,
          events: {
            ...DEFAULT_CONFIG.events,
            ...(parsed.events && typeof parsed.events === 'object' ? parsed.events : {}),
          },
        }
      }
    }
  } catch {
    console.warn('Failed to parse alert rules from localStorage')
  }

  function syncBackendWebhookConfig(val: AlertRuleConfig) {
    try {
      const url = deskStore.deskHttpUrl('local', '/api/alerts/config')
      void fetch(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          webhook_enabled: val.webhookEnabled,
          webhook_format: val.webhookFormat,
          webhook_url: val.webhookUrl.trim(),
        }),
      }).catch(() => {})
    } catch {}
  }

  watch(
    config,
    (val) => {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(val))
      syncBackendWebhookConfig(val)
    },
    { deep: true }
  )

  const desktopPermission = computed(() => {
    if (typeof window === 'undefined' || !('Notification' in window)) {
      return 'unsupported'
    }
    return Notification.permission
  })

  const isAnyAlertEnabled = computed(
    () => config.value.desktopEnabled || (config.value.webhookEnabled && Boolean(config.value.webhookUrl.trim()))
  )

  async function requestDesktopPermission(): Promise<string> {
    if (typeof window === 'undefined' || !('Notification' in window)) {
      return 'unsupported'
    }
    const perm = await Notification.requestPermission()
    if (perm === 'granted') {
      config.value.desktopEnabled = true
    }
    return perm
  }

  function recordHistory(entry: Omit<AlertLogEntry, 'id' | 'timestamp'>) {
    history.value.unshift({
      ...entry,
      id: `al_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
      timestamp: Date.now(),
    })
    if (history.value.length > 30) {
      history.value.length = 30
    }
  }

  async function dispatchAlert(
    event: AlertEventKind | 'test',
    title: string,
    message: string,
    pane: string,
    desk: string
  ): Promise<{ ok: boolean; delivery: string; error?: string }> {
    const deliveries: string[] = []
    let webhookErr: string | undefined

    if (
      config.value.desktopEnabled &&
      typeof window !== 'undefined' &&
      'Notification' in window &&
      Notification.permission === 'granted'
    ) {
      try {
        new Notification(`NioCM: ${title}`, {
          body: `${message} (${desk} / ${pane})`,
          tag: `niocm-${pane}-${event}`,
        })
        deliveries.push('desktop')
      } catch {}
    }

    if (config.value.webhookEnabled && config.value.webhookUrl.trim()) {
      try {
        await ws.sendCommand(
          'send_alert_webhook',
          {
            url: config.value.webhookUrl.trim(),
            format: config.value.webhookFormat,
            event,
            title,
            message,
            pane,
            desk,
          },
          'local'
        )
        deliveries.push(config.value.webhookFormat)
      } catch (e: unknown) {
        webhookErr = e instanceof Error ? e.message : String(e)
        deliveries.push(`${config.value.webhookFormat} (failed)`)
      }
    }

    const deliveryText = deliveries.length > 0 ? deliveries.join(' + ') : 'none'
    recordHistory({ event, title, message, pane, desk, delivery: deliveryText })
    return { ok: !webhookErr, delivery: deliveryText, error: webhookErr }
  }

  async function notifyPaneTransition(params: {
    paneId: string
    paneTitle: string
    deskName: string
    prevStatus?: string
    nextStatus: string
  }) {
    const { paneId, paneTitle, deskName, prevStatus, nextStatus } = params
    if (nextStatus !== 'needs_input' && nextStatus !== 'done' && nextStatus !== 'error') {
      return
    }
    if (prevStatus === nextStatus) return
    if (!config.value.events[nextStatus]) return
    if (!isAnyAlertEnabled.value) return
    if (
      config.value.notifyOnlyWhenBackground &&
      typeof document !== 'undefined' &&
      !document.hidden
    ) {
      return
    }

    const dedupeKey = `${paneId}:${nextStatus}`
    const now = Date.now()
    const last = lastNotifiedAt.get(dedupeKey) || 0
    if (now - last < 3000) return
    lastNotifiedAt.set(dedupeKey, now)

    const labelMap: Record<AlertEventKind, { title: string; msg: string }> = {
      needs_input: {
        title: `${paneTitle} needs input`,
        msg: 'Agent is waiting for confirmation or your next prompt.',
      },
      done: {
        title: `${paneTitle} finished`,
        msg: 'Session completed cleanly.',
      },
      error: {
        title: `${paneTitle} encountered an error`,
        msg: 'Process exited with a non-zero status.',
      },
    }

    const copy = labelMap[nextStatus]
    await dispatchAlert(nextStatus, copy.title, copy.msg, paneTitle, deskName)
  }

  async function sendTestAlert() {
    return dispatchAlert(
      'test',
      'Test Alert from NioCM',
      'Your Desktop & Webhook alert rules are connected.',
      'NioAI',
      'local'
    )
  }

  function clearHistory() {
    history.value = []
  }

  return {
    config,
    history,
    desktopPermission,
    isAnyAlertEnabled,
    requestDesktopPermission,
    notifyPaneTransition,
    sendTestAlert,
    clearHistory,
  }
})
