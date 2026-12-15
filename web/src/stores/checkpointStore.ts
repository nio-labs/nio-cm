import { ref } from 'vue'
import { defineStore } from 'pinia'
import { useDeskStore } from './deskStore'

export interface CheckpointRecord {
  id: string
  cwd: string
  label: string
  ref_name: string
  commit: string
  head: string
  created_at_ms: number
}

export const useCheckpointStore = defineStore('checkpoints', () => {
  const deskStore = useDeskStore()

  const checkpoints = ref<CheckpointRecord[]>([])
  const loading = ref(false)
  const creating = ref(false)
  const restoringId = ref<string | null>(null)
  const errorMsg = ref('')
  const statusMsg = ref('')

  async function loadCheckpoints(cwd = '', deskId = 'local') {
    loading.value = true
    errorMsg.value = ''
    try {
      const q = cwd.trim() ? `?cwd=${encodeURIComponent(cwd.trim())}` : ''
      const res = await fetch(deskStore.deskHttpUrl(deskId, `/api/checkpoints${q}`))
      const data = await res.json()
      if (data?.ok && Array.isArray(data.checkpoints)) {
        checkpoints.value = data.checkpoints
      }
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      loading.value = false
    }
  }

  async function createCheckpoint(
    cwd: string,
    label: string,
    deskId = 'local'
  ): Promise<CheckpointRecord | null> {
    creating.value = true
    errorMsg.value = ''
    statusMsg.value = ''
    try {
      const res = await fetch(deskStore.deskHttpUrl(deskId, '/api/checkpoints'), {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ cwd, label }),
      })
      const data = await res.json()
      if (data?.ok && data.checkpoint) {
        checkpoints.value.unshift(data.checkpoint)
        statusMsg.value = `Saved checkpoint "${data.checkpoint.label}".`
        return data.checkpoint as CheckpointRecord
      }
      errorMsg.value = data?.error || 'Failed to create checkpoint.'
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      creating.value = false
    }
    return null
  }

  async function restoreCheckpoint(id: string, cwd = '', deskId = 'local'): Promise<boolean> {
    restoringId.value = id
    errorMsg.value = ''
    statusMsg.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl(deskId, `/api/checkpoints/${encodeURIComponent(id)}/restore`),
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ cwd }),
        }
      )
      const data = await res.json()
      if (data?.ok) {
        statusMsg.value = `Restored working tree to "${data.checkpoint?.label || id}".`
        return true
      }
      errorMsg.value = data?.error || 'Failed to restore checkpoint.'
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    } finally {
      restoringId.value = null
    }
    return false
  }

  async function deleteCheckpoint(id: string, deskId = 'local') {
    errorMsg.value = ''
    try {
      const res = await fetch(
        deskStore.deskHttpUrl(deskId, `/api/checkpoints/${encodeURIComponent(id)}`),
        { method: 'DELETE' }
      )
      const data = await res.json()
      if (data?.ok) {
        checkpoints.value = checkpoints.value.filter((c) => c.id !== id)
      }
    } catch (e: unknown) {
      errorMsg.value = e instanceof Error ? e.message : String(e)
    }
  }

  return {
    checkpoints,
    loading,
    creating,
    restoringId,
    errorMsg,
    statusMsg,
    loadCheckpoints,
    createCheckpoint,
    restoreCheckpoint,
    deleteCheckpoint,
  }
})
