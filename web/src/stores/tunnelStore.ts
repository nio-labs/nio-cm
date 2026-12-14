import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { useWebSocket } from '../composables/useWebSocket'

export interface PortForwardRule {
  id: string
  desk_id: string
  remote_port: number
  local_port: number
}

export interface StartPortForwardInput {
  deskId: string
  remoteUrl: string
  token?: string
  remotePort: number
  localPort: number
}

export const useTunnelStore = defineStore('tunnel', () => {
  const ws = useWebSocket()
  const forwards = ref<PortForwardRule[]>([])
  const loading = ref(false)
  const error = ref('')

  const activeCount = computed(() => forwards.value.length)

  function findForward(deskId: string, remotePort: number): PortForwardRule | undefined {
    return forwards.value.find(
      (f) => f.desk_id === deskId && f.remote_port === remotePort
    )
  }

  function forwardsForDesk(deskId: string): PortForwardRule[] {
    return forwards.value.filter((f) => f.desk_id === deskId)
  }

  async function refreshForwards(): Promise<PortForwardRule[]> {
    if (!ws.isConnected('local').value) return forwards.value
    loading.value = true
    error.value = ''
    try {
      const res = await ws.sendCommand('port_forward_list', {}, 'local')
      const list = Array.isArray(res?.forwards) ? (res.forwards as PortForwardRule[]) : []
      forwards.value = list
      return list
    } catch (e: unknown) {
      error.value = e instanceof Error ? e.message : String(e)
      return forwards.value
    } finally {
      loading.value = false
    }
  }

  async function startForward(input: StartPortForwardInput): Promise<PortForwardRule | null> {
    error.value = ''
    try {
      const res = await ws.sendCommand(
        'port_forward_start',
        {
          deskId: input.deskId,
          remoteUrl: input.remoteUrl,
          token: input.token,
          remotePort: Number(input.remotePort),
          localPort: Number(input.localPort),
        },
        'local'
      )
      const created = (res?.forward ?? null) as PortForwardRule | null
      if (created) {
        const idx = forwards.value.findIndex((f) => f.id === created.id)
        if (idx >= 0) {
          forwards.value[idx] = created
        } else {
          forwards.value.push(created)
        }
      } else {
        await refreshForwards()
      }
      return created
    } catch (e: unknown) {
      error.value = e instanceof Error ? e.message : String(e)
      throw e
    }
  }

  async function stopForward(id: string): Promise<void> {
    error.value = ''
    try {
      await ws.sendCommand('port_forward_stop', { id }, 'local')
      forwards.value = forwards.value.filter((f) => f.id !== id)
    } catch (e: unknown) {
      error.value = e instanceof Error ? e.message : String(e)
      throw e
    }
  }

  async function stopAllForwards(): Promise<void> {
    const ids = forwards.value.map((f) => f.id)
    for (const id of ids) {
      await stopForward(id).catch(() => {})
    }
  }

  return {
    forwards,
    loading,
    error,
    activeCount,
    findForward,
    forwardsForDesk,
    refreshForwards,
    startForward,
    stopForward,
    stopAllForwards,
  }
})
