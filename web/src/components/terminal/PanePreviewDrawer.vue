<script setup lang="ts">
import { computed, ref, watch } from 'vue'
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
</script>

<template>
  <div class="flex flex-col h-full w-full md:w-[46%] min-w-[260px] border-l border-border bg-card/95 shrink-0">
    <div class="h-8 px-2.5 border-b border-border flex items-center justify-between gap-2 bg-muted/30 shrink-0">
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
        class="w-full h-full border-0 bg-white"
      ></iframe>

      <div v-else-if="target.kind === 'image'" class="h-full w-full flex items-center justify-center p-3">
        <img :src="imageSrc" :alt="target.title" class="max-w-full max-h-full object-contain rounded border border-border/60" />
      </div>

      <div v-else class="p-4 text-foreground prose-sm" v-html="renderedHtml"></div>
    </div>
  </div>
</template>
