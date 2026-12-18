<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { useDeskStore } from '../../stores/deskStore'
import Button from '../ui/Button.vue'
import Badge from '../ui/Badge.vue'

export interface PreviewTarget {
  kind: 'web' | 'image' | 'markdown'
  title: string
  url?: string
  filePath?: string
}

const props = defineProps<{
  target: PreviewTarget
  deskId: string
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const deskStore = useDeskStore()
const iframeKey = ref(1)
const webUrlInput = ref(props.target.url || '')
const loading = ref(false)
const errorMsg = ref('')
const rawText = ref('')
const imageSrc = ref('')

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

function renderMarkdownSimple(md: string): string {
  const escaped = escapeHtml(md)
  const lines = escaped.split(/\r?\n/)
  const out: string[] = []
  let inCode = false

  for (const line of lines) {
    if (line.startsWith('```')) {
      out.push(
        inCode
          ? '</code></pre>'
          : '<pre class="rounded-md bg-muted/70 p-2.5 overflow-x-auto text-[11px] font-mono my-2"><code>'
      )
      inCode = !inCode
      continue
    }
    if (inCode) {
      out.push(`${line}\n`)
      continue
    }
    if (line.startsWith('### ')) {
      out.push(`<h3 class="text-xs font-semibold mt-3 mb-1">${line.slice(4)}</h3>`)
    } else if (line.startsWith('## ')) {
      out.push(`<h2 class="text-sm font-semibold mt-3 mb-1">${line.slice(3)}</h2>`)
    } else if (line.startsWith('# ')) {
      out.push(`<h1 class="text-base font-bold mt-2 mb-1.5">${line.slice(2)}</h1>`)
    } else if (line.startsWith('- ') || line.startsWith('* ')) {
      out.push(`<li class="ml-4 list-disc text-xs leading-relaxed">${line.slice(2)}</li>`)
    } else if (line.trim() === '') {
      out.push('<div class="h-2"></div>')
    } else {
      const formatted = line
        .replace(/`([^`]+)`/g, '<code class="px-1 py-0.5 rounded bg-muted text-[11px] font-mono">$1</code>')
        .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
      out.push(`<p class="text-xs leading-relaxed">${formatted}</p>`)
    }
  }
  if (inCode) out.push('</code></pre>')
  return out.join('\n')
}

const renderedHtml = computed(() => renderMarkdownSimple(rawText.value))

async function loadTarget() {
  errorMsg.value = ''
  rawText.value = ''
  imageSrc.value = ''
  if (props.target.kind === 'web') {
    webUrlInput.value = props.target.url || ''
    return
  }
  const path = props.target.filePath
  if (!path) return
  const fileUrl = deskStore.deskHttpUrl(
    props.deskId,
    `/api/files?path=${encodeURIComponent(path)}`
  )
  if (props.target.kind === 'image') {
    imageSrc.value = fileUrl
    return
  }
  loading.value = true
  try {
    const res = await fetch(fileUrl)
    if (!res.ok) {
      errorMsg.value = `Failed to load file (${res.status})`
      return
    }
    rawText.value = await res.text()
  } catch (err: any) {
    errorMsg.value = err?.message || 'Unable to load preview file'
  } finally {
    loading.value = false
  }
}

watch(() => props.target, loadTarget, { immediate: true, deep: true })

function reloadPreview() {
  if (props.target.kind === 'web') {
    iframeKey.value++
  } else {
    loadTarget()
  }
}

function openExternal() {
  const href = props.target.kind === 'web' ? webUrlInput.value : imageSrc.value
  if (href) window.open(href, '_blank', 'noopener,noreferrer')
}

const initW = typeof window !== 'undefined' ? Math.min(540, Math.max(300, window.innerWidth - 24)) : 480
const initH = typeof window !== 'undefined' ? Math.min(460, Math.max(240, window.innerHeight - 96)) : 420
const boxWidth = ref(initW)
const boxHeight = ref(initH)
const posX = ref(typeof window !== 'undefined' ? Math.max(12, window.innerWidth - initW - 16) : 40)
const posY = ref(typeof window !== 'undefined' ? Math.max(52, window.innerHeight - initH - 24) : 64)
const isDragging = ref(false)
const isResizing = ref(false)

let dragStartX = 0
let dragStartY = 0
let dragOrigX = 0
let dragOrigY = 0
let resizeOrigW = 0
let resizeOrigH = 0

function clampPosition() {
  if (typeof window === 'undefined') return
  boxWidth.value = Math.min(boxWidth.value, Math.max(300, window.innerWidth - 16))
  boxHeight.value = Math.min(boxHeight.value, Math.max(220, window.innerHeight - 60))
  posX.value = Math.max(8, Math.min(posX.value, window.innerWidth - boxWidth.value - 8))
  posY.value = Math.max(8, Math.min(posY.value, window.innerHeight - 44))
}

function startDrag(ev: PointerEvent) {
  if ((ev.target as HTMLElement)?.closest('button, input')) return
  isDragging.value = true
  dragStartX = ev.clientX
  dragStartY = ev.clientY
  dragOrigX = posX.value
  dragOrigY = posY.value
  window.addEventListener('pointermove', onPointerMove)
  window.addEventListener('pointerup', stopPointerAction)
}

function startResize(ev: PointerEvent) {
  ev.stopPropagation()
  isResizing.value = true
  dragStartX = ev.clientX
  dragStartY = ev.clientY
  resizeOrigW = boxWidth.value
  resizeOrigH = boxHeight.value
  window.addEventListener('pointermove', onPointerMove)
  window.addEventListener('pointerup', stopPointerAction)
}

function onPointerMove(ev: PointerEvent) {
  if (isDragging.value) {
    const dx = ev.clientX - dragStartX
    const dy = ev.clientY - dragStartY
    posX.value = dragOrigX + dx
    posY.value = dragOrigY + dy
    clampPosition()
  } else if (isResizing.value) {
    const dx = ev.clientX - dragStartX
    const dy = ev.clientY - dragStartY
    boxWidth.value = Math.max(300, resizeOrigW + dx)
    boxHeight.value = Math.max(220, resizeOrigH + dy)
    clampPosition()
  }
}

function stopPointerAction() {
  isDragging.value = false
  isResizing.value = false
  window.removeEventListener('pointermove', onPointerMove)
  window.removeEventListener('pointerup', stopPointerAction)
}

onMounted(() => {
  clampPosition()
  window.addEventListener('resize', clampPosition)
})

onUnmounted(() => {
  stopPointerAction()
  window.removeEventListener('resize', clampPosition)
})
</script>

<template>
  <Teleport to="body">
    <div
      :style="{
        left: `${posX}px`,
        top: `${posY}px`,
        width: `${boxWidth}px`,
        height: `${boxHeight}px`,
      }"
      class="fixed z-45 flex flex-col rounded-xl border border-border bg-card/98 shadow-2xl backdrop-blur-md overflow-hidden"
    >
      <div
        class="h-8 px-2.5 border-b border-border flex items-center justify-between gap-2 bg-muted/40 shrink-0 cursor-move select-none"
        @pointerdown="startDrag"
      >
        <div class="flex items-center gap-1.5 min-w-0 flex-1">
          <Badge variant="outline" class="text-[9px] uppercase shrink-0">{{ target.kind }}</Badge>
          <span class="text-[11px] font-medium truncate text-foreground">{{ target.title }}</span>
        </div>
        <div class="flex items-center gap-1 shrink-0">
          <Button variant="ghost" size="sm" class="h-6 px-1.5 text-[10px]" @click="reloadPreview">Reload</Button>
          <Button
            v-if="target.kind === 'web' || imageSrc"
            variant="ghost"
            size="sm"
            class="h-6 px-1.5 text-[10px]"
            @click="openExternal"
          >
            Tab ↗
          </Button>
          <Button variant="ghost" size="sm" class="h-6 px-1.5 text-[10px]" @click="emit('close')">✕</Button>
        </div>
      </div>

      <!-- URL Bar for Web Preview -->
      <div v-if="target.kind === 'web'" class="px-2 py-1 border-b border-border/60 bg-background/60 flex items-center gap-1.5 shrink-0">
        <input
          v-model="webUrlInput"
          type="text"
          @keyup.enter="iframeKey++"
          class="flex-1 h-6 px-2 rounded border border-border bg-background text-[11px] font-mono text-foreground outline-none focus:border-primary"
        />
        <Button variant="outline" size="sm" class="h-6 px-2 text-[10px]" @click="iframeKey++">Go</Button>
      </div>

      <div class="flex-1 min-h-0 overflow-auto relative bg-background">
        <div v-if="loading" class="p-4 text-xs text-muted-foreground">Loading preview…</div>
        <div v-else-if="errorMsg" class="p-4 text-xs text-destructive">{{ errorMsg }}</div>

        <iframe
          v-else-if="target.kind === 'web'"
          :key="iframeKey"
          :src="webUrlInput"
          :class="['w-full h-full border-0 bg-white', (isDragging || isResizing) ? 'pointer-events-none' : '']"
        ></iframe>

        <div v-else-if="target.kind === 'image'" class="h-full w-full flex items-center justify-center p-3">
          <img :src="imageSrc" :alt="target.title" class="max-w-full max-h-full object-contain rounded border border-border/60" />
        </div>

        <div v-else class="p-4 text-foreground prose-sm" v-html="renderedHtml"></div>
      </div>

      <!-- Bottom-Right Resize Handle -->
      <div
        class="absolute right-0 bottom-0 h-3.5 w-3.5 cursor-nwse-resize z-10 flex items-end justify-end p-0.5 text-muted-foreground/60 hover:text-primary"
        title="Drag to resize"
        @pointerdown="startResize"
      >
        <svg viewBox="0 0 10 10" class="w-2.5 h-2.5" fill="none" stroke="currentColor" stroke-width="1.3">
          <path d="M9 3L3 9M9 6.5L6.5 9" />
        </svg>
      </div>
    </div>
  </Teleport>
</template>
