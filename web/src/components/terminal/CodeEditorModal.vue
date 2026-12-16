<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { basicSetup } from 'codemirror'
import { Compartment, EditorState } from '@codemirror/state'
import { EditorView, keymap } from '@codemirror/view'
import { HighlightStyle, LanguageDescription, syntaxHighlighting } from '@codemirror/language'
import { languages } from '@codemirror/language-data'
import { tags } from '@lezer/highlight'
import { showMinimap } from '@replit/codemirror-minimap'
import { HugeiconsIcon } from '@hugeicons/vue'
import { Cancel01Icon, CodeIcon, File02Icon, Folder01Icon, Settings01Icon } from '@hugeicons/core-free-icons'
import AppModal from '../ui/AppModal.vue'
import Button from '../ui/Button.vue'
import { useWebSocket } from '../../composables/useWebSocket'
import { isTerminalThemeDark } from '../../composables/terminalThemes'
import {
  detectPreviewKind,
  formatJsonPreview,
  parseCsvRows,
  renderMarkdownHtml,
} from '../../composables/useFilePreview'
import { useSettingsStore } from '../../stores/settingsStore'

const props = defineProps<{
  initialDir: string
  deskId?: string
  initialFile?: string
  initialLine?: number
}>()

const emit = defineEmits<{
  close: []
}>()

const ws = useWebSocket()
const settingsStore = useSettingsStore()
const activeDeskId = computed(() => props.deskId || 'local')

const mode = ref<'picker' | 'editor'>('picker')
const pickerDir = ref(props.initialDir || '~')
const pickerFilter = ref('')
const pickerDirs = ref<string[]>([])
const pickerFiles = ref<string[]>([])
const pickerLoading = ref(false)
const pickerError = ref('')

const activeFilePath = ref('')
const savedContent = ref('')
const currentContent = ref('')
const editorError = ref('')
const saving = ref(false)
const saveNotice = ref('')

const EDITOR_PREFS_KEY = 'niocm_editor_prefs'
let savedPrefs: { showMap?: boolean; autoSave?: boolean; wordWrap?: boolean } = {}
try {
  const raw = localStorage.getItem(EDITOR_PREFS_KEY)
  if (raw) savedPrefs = JSON.parse(raw)
} catch (_) {}

const showMap = ref(savedPrefs.showMap ?? true)
const autoSave = ref(savedPrefs.autoSave ?? false)
const wordWrap = ref(savedPrefs.wordWrap ?? false)
const showPreview = ref(false)
const showConfigPopover = ref(false)
const configMenuRoot = ref<HTMLElement | null>(null)
let autoSaveTimer: ReturnType<typeof setTimeout> | null = null

const editorHost = ref<HTMLElement | null>(null)
let editorView: EditorView | null = null
const themeCompartment = new Compartment()
const langCompartment = new Compartment()
const minimapCompartment = new Compartment()
const wrapCompartment = new Compartment()

const isDirty = computed(() => currentContent.value !== savedContent.value)
const activeFileName = computed(() => {
  const parts = activeFilePath.value.split(/[\\/]/)
  return parts[parts.length - 1] || activeFilePath.value
})
const previewKind = computed(() => detectPreviewKind(activeFilePath.value))
const markdownHtml = computed(() =>
  previewKind.value === 'markdown' ? renderMarkdownHtml(currentContent.value) : ''
)
const jsonPreview = computed(() =>
  previewKind.value === 'json' ? formatJsonPreview(currentContent.value) : null
)
const csvRows = computed(() =>
  previewKind.value === 'csv'
    ? parseCsvRows(currentContent.value, activeFilePath.value.toLowerCase().endsWith('.tsv') ? '\t' : ',')
    : []
)

const filteredDirs = computed(() => {
  const q = pickerFilter.value.trim().toLowerCase()
  if (!q) return pickerDirs.value
  return pickerDirs.value.filter((d) => d === '..' || d.toLowerCase().includes(q))
})

const filteredFiles = computed(() => {
  const q = pickerFilter.value.trim().toLowerCase()
  if (!q) return pickerFiles.value
  return pickerFiles.value.filter((f) => f.toLowerCase().includes(q))
})

function buildThemeExtension() {
  const palette = settingsStore.getActiveTerminalPalette()
  const dark = isTerminalThemeDark(settingsStore.terminalTheme)
  const bg = palette.background || (dark ? '#18181b' : '#ffffff')
  const fg = palette.foreground || (dark ? '#e4e4e7' : '#18181b')
  const gutterFg = palette.brightBlack || (dark ? '#71717a' : '#71717a')
  const selection = palette.selectionBackground || (dark ? 'rgba(56, 189, 248, 0.25)' : 'rgba(13, 148, 136, 0.2)')
  const cursorColor = palette.cursor || fg

  const uiTheme = EditorView.theme(
    {
      '&': {
        height: '100%',
        backgroundColor: bg,
        color: fg,
        fontFamily: settingsStore.fontFamily,
        fontSize: `${settingsStore.terminalFontSize}px`,
      },
      '.cm-scroller': {
        overflow: 'auto',
        fontFamily: settingsStore.fontFamily,
        lineHeight: '1.5',
      },
      '.cm-gutters': {
        backgroundColor: bg,
        color: gutterFg,
        borderRight: `1px solid ${dark ? 'rgba(255,255,255,0.08)' : 'rgba(0,0,0,0.08)'}`,
      },
      '.cm-activeLine': {
        backgroundColor: dark ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.03)',
      },
      '.cm-activeLineGutter': {
        backgroundColor: dark ? 'rgba(255,255,255,0.06)' : 'rgba(0,0,0,0.05)',
        color: fg,
      },
      '.cm-cursor, .cm-dropCursor': {
        borderLeftColor: cursorColor,
      },
      '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection': {
        backgroundColor: `${selection} !important`,
      },
      '.cm-minimap-gutter': {
        borderLeft: `1px solid ${dark ? 'rgba(255,255,255,0.08)' : 'rgba(0,0,0,0.08)'}`,
        backgroundColor: bg,
      },
    },
    { dark }
  )

  const highlight = HighlightStyle.define([
    { tag: tags.comment, color: gutterFg, fontStyle: 'italic' },
    { tag: [tags.keyword, tags.operatorKeyword, tags.controlKeyword], color: palette.magenta || '#c084fc' },
    { tag: [tags.string, tags.special(tags.string)], color: palette.green || '#4ade80' },
    { tag: [tags.number, tags.bool, tags.null], color: palette.yellow || '#facc15' },
    { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: palette.blue || '#60a5fa' },
    { tag: [tags.typeName, tags.className, tags.definition(tags.typeName)], color: palette.cyan || '#22d3ee' },
    { tag: [tags.propertyName, tags.attributeName], color: palette.red || '#f87171' },
    { tag: [tags.variableName, tags.punctuation], color: fg },
  ])

  return [uiTheme, syntaxHighlighting(highlight)]
}

function buildMinimapExtension(enabled: boolean) {
  if (!enabled) return []
  return showMinimap.compute([], () => ({
    create: () => ({ dom: document.createElement('div') }),
    displayText: 'blocks',
    showOverlay: 'always',
  }))
}

async function fetchEntries(targetPath: string) {
  pickerLoading.value = true
  pickerError.value = ''
  const connectedRef = ws.isConnected(activeDeskId.value)
  if (!connectedRef.value) {
    ws.connect(activeDeskId.value)
    pickerError.value = 'Connecting to NioCM server…'
    pickerLoading.value = false
    return
  }
  try {
    const res = await ws.sendCommand('list_files', { path: targetPath }, activeDeskId.value)
    pickerDirs.value = res.dirs || []
    pickerFiles.value = res.files || []
    pickerDir.value = res.current || targetPath
  } catch (e: any) {
    pickerError.value = String(e)
  } finally {
    pickerLoading.value = false
  }
}

watch(
  () => ws.isConnected(activeDeskId.value).value,
  (connected) => {
    if (connected && mode.value === 'picker' && pickerError.value) {
      fetchEntries(pickerDir.value)
    }
  }
)

function joinPath(base: string, child: string): string {
  const sep = base.includes('\\') ? '\\' : '/'
  if (child === '..') {
    const normalized = base.replace(/[\\/]+$/, '')
    const idx = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'))
    if (idx <= 0) return normalized.includes(':') ? `${normalized.slice(0, 2)}\\` : '/'
    const parent = normalized.slice(0, idx)
    return parent.endsWith(':') ? `${parent}\\` : parent
  }
  const trimmed = base.replace(/[\\/]+$/, '')
  return `${trimmed}${sep}${child}`
}

function selectDir(dir: string) {
  pickerFilter.value = ''
  fetchEntries(joinPath(pickerDir.value, dir))
}

async function openFile(fileName: string, targetLine?: number) {
  const isAbs =
    fileName.startsWith('/') ||
    fileName.startsWith('~') ||
    /^[A-Za-z]:[\\/]/.test(fileName)
  const fullPath = isAbs ? fileName : joinPath(pickerDir.value, fileName)
  pickerLoading.value = true
  pickerError.value = ''
  try {
    const res = await ws.sendCommand('read_file', { path: fullPath }, activeDeskId.value)
    activeFilePath.value = res.path || fullPath
    savedContent.value = res.content ?? ''
    currentContent.value = savedContent.value
    editorError.value = ''
    saveNotice.value = ''
    mode.value = 'editor'
    await nextTick()
    await mountOrUpdateEditor()
    if (editorView && targetLine && targetLine >= 1) {
      const clamped = Math.min(targetLine, editorView.state.doc.lines)
      const lineInfo = editorView.state.doc.line(clamped)
      editorView.dispatch({
        selection: { anchor: lineInfo.from },
        effects: EditorView.scrollIntoView(lineInfo.from, { y: 'center' }),
      })
      editorView.focus()
    }
  } catch (e: any) {
    pickerError.value = String(e)
  } finally {
    pickerLoading.value = false
  }
}

async function mountOrUpdateEditor() {
  if (!editorHost.value) return
  const matched = LanguageDescription.matchFilename(languages, activeFilePath.value)
  const langExt = matched ? await matched.load() : []

  if (editorView) {
    editorView.destroy()
    editorView = null
  }

  editorView = new EditorView({
    parent: editorHost.value,
    state: EditorState.create({
      doc: currentContent.value,
      extensions: [
        basicSetup,
        themeCompartment.of(buildThemeExtension()),
        langCompartment.of(langExt),
        minimapCompartment.of(buildMinimapExtension(showMap.value)),
        wrapCompartment.of(wordWrap.value ? EditorView.lineWrapping : []),
        keymap.of([
          {
            key: 'Mod-s',
            run: () => {
              void saveFile()
              return true
            },
          },
        ]),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) {
            currentContent.value = update.state.doc.toString()
            saveNotice.value = ''
            if (autoSave.value) {
              if (autoSaveTimer) clearTimeout(autoSaveTimer)
              autoSaveTimer = setTimeout(() => {
                void saveFile()
              }, 800)
            }
          }
        }),
      ],
    }),
  })
}

async function saveFile() {
  if (!activeFilePath.value || saving.value) return
  saving.value = true
  editorError.value = ''
  try {
    await ws.sendCommand(
      'write_file',
      {
        path: activeFilePath.value,
        content: currentContent.value,
      },
      activeDeskId.value
    )
    savedContent.value = currentContent.value
    saveNotice.value = 'Saved'
    setTimeout(() => {
      if (saveNotice.value === 'Saved') saveNotice.value = ''
    }, 2000)
  } catch (e: any) {
    editorError.value = String(e)
  } finally {
    saving.value = false
  }
}

function saveEditorPrefs() {
  try {
    localStorage.setItem(
      EDITOR_PREFS_KEY,
      JSON.stringify({
        showMap: showMap.value,
        autoSave: autoSave.value,
        wordWrap: wordWrap.value,
      })
    )
  } catch (_) {}
}

function toggleMinimap() {
  showMap.value = !showMap.value
  saveEditorPrefs()
  if (editorView) {
    editorView.dispatch({
      effects: minimapCompartment.reconfigure(buildMinimapExtension(showMap.value)),
    })
  }
}

function toggleAutoSave() {
  autoSave.value = !autoSave.value
  saveEditorPrefs()
  if (autoSave.value && isDirty.value) {
    void saveFile()
  }
}

function toggleWordWrap() {
  wordWrap.value = !wordWrap.value
  saveEditorPrefs()
  if (editorView) {
    editorView.dispatch({
      effects: wrapCompartment.reconfigure(wordWrap.value ? EditorView.lineWrapping : []),
    })
  }
}

function closeConfigOnOutsidePointer(event: PointerEvent) {
  if (!configMenuRoot.value?.contains(event.target as Node)) {
    showConfigPopover.value = false
  }
}

watch(showConfigPopover, (open) => {
  if (open) window.addEventListener('pointerdown', closeConfigOnOutsidePointer)
  else window.removeEventListener('pointerdown', closeConfigOnOutsidePointer)
})

function backToPicker() {
  mode.value = 'picker'
  fetchEntries(pickerDir.value)
}

watch(
  () => [settingsStore.terminalTheme, settingsStore.fontFamily, settingsStore.terminalFontSize],
  () => {
    if (editorView) {
      editorView.dispatch({
        effects: themeCompartment.reconfigure(buildThemeExtension()),
      })
    }
  }
)

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape' && mode.value === 'editor') {
    e.preventDefault()
    emit('close')
  }
}

onMounted(() => {
  if (props.initialFile) {
    void openFile(props.initialFile, props.initialLine)
  } else {
    fetchEntries(pickerDir.value)
  }
  window.addEventListener('keydown', onGlobalKeydown)
})

onUnmounted(() => {
  window.removeEventListener('keydown', onGlobalKeydown)
  window.removeEventListener('pointerdown', closeConfigOnOutsidePointer)
  if (autoSaveTimer) clearTimeout(autoSaveTimer)
  editorView?.destroy()
  editorView = null
})
</script>

<template>
  <AppModal
    v-if="mode === 'picker'"
    title="Open file in Code Editor"
    description="Browse folders and select a file to edit."
    @close="emit('close')"
  >
    <template #icon><HugeiconsIcon :icon="CodeIcon" class="w-4 h-4" /></template>
    <div class="space-y-4">
      <div class="space-y-3">
        <div class="flex items-center gap-2">
          <input
            v-model="pickerDir"
            @keydown.enter.prevent="fetchEntries(pickerDir)"
            type="text"
            class="min-w-0 flex-1 h-9 px-3 rounded-md border border-border bg-background text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15 font-mono"
            aria-label="Folder path"
            placeholder="/path/to/folder"
          />
          <Button variant="outline" size="sm" class="h-9" @click="fetchEntries(pickerDir)">Go</Button>
        </div>
        <input
          v-model="pickerFilter"
          type="text"
          class="w-full h-9 px-3 rounded-md border border-border bg-muted/30 text-foreground text-xs outline-none focus:border-primary focus:ring-2 focus:ring-primary/15"
          aria-label="Search files and folders"
          placeholder="Search files & folders"
          autofocus
        />
      </div>

      <div v-if="pickerError" class="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-[11px] text-destructive">
        {{ pickerError }}
      </div>

      <div class="h-60 overflow-y-auto rounded-lg border border-border bg-muted/20 relative [scrollbar-width:thin]">
        <div v-if="pickerLoading" class="absolute inset-0 flex items-center justify-center bg-background/50">
          <span class="text-xs text-muted-foreground">Loading...</span>
        </div>
        <ul v-else-if="filteredDirs.length || filteredFiles.length" class="py-1">
          <li
            v-for="d in filteredDirs"
            :key="`dir-${d}`"
            @click="selectDir(d)"
            class="px-4 py-1.5 text-xs text-foreground hover:bg-secondary cursor-pointer flex items-center gap-2"
          >
            <HugeiconsIcon :icon="Folder01Icon" class="w-3.5 h-3.5 text-muted-foreground shrink-0" />
            <span :class="{ 'font-medium text-primary': d === '..' }" class="truncate">{{ d }}</span>
          </li>
          <li
            v-for="f in filteredFiles"
            :key="`file-${f}`"
            @click="openFile(f)"
            class="px-4 py-1.5 text-xs text-foreground hover:bg-secondary cursor-pointer flex items-center gap-2"
          >
            <HugeiconsIcon :icon="File02Icon" class="w-3.5 h-3.5 text-primary shrink-0" />
            <span class="truncate font-mono text-[11px]">{{ f }}</span>
          </li>
        </ul>
        <div v-else class="p-4 text-center text-xs text-muted-foreground">
          No files or folders found
        </div>
      </div>
    </div>
    <template #footer>
      <Button variant="ghost" size="sm" @click="emit('close')">Cancel</Button>
    </template>
  </AppModal>

  <Teleport v-else to="body">
    <div
      class="fixed inset-0 bg-black/50 dark:bg-black/70 z-50 flex items-center justify-center p-4"
      @mousedown.self="emit('close')"
    >
      <div
        role="dialog"
        aria-modal="true"
        class="bg-card border border-border rounded-xl shadow-2xl max-w-5xl w-full h-[85dvh] flex flex-col overflow-hidden"
      >
        <div class="flex items-center justify-between gap-3 px-4 py-3 border-b border-border bg-muted/30 shrink-0">
          <div class="flex items-center gap-2.5 min-w-0">
            <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-primary/10 text-primary">
              <HugeiconsIcon :icon="CodeIcon" class="w-4 h-4" />
            </div>
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <h2 class="text-xs font-medium text-foreground truncate">{{ activeFileName }}</h2>
                <span v-if="isDirty" class="text-[10px] text-amber-500 font-medium">● Modified</span>
                <span v-else-if="saveNotice" class="text-[10px] text-primary font-medium">{{ saveNotice }}</span>
              </div>
              <p class="text-[10px] font-mono text-muted-foreground truncate">{{ activeFilePath }}</p>
            </div>
          </div>

          <div class="flex items-center gap-1.5 shrink-0">
            <Button variant="outline" size="sm" class="h-7 text-[11px] gap-1.5" @click="backToPicker">
              <HugeiconsIcon :icon="File02Icon" class="w-3 h-3" />
              Files
            </Button>

            <Button
              v-if="previewKind"
              :variant="showPreview ? 'secondary' : 'outline'"
              size="sm"
              class="h-7 text-[11px]"
              @click="showPreview = !showPreview"
            >
              {{ showPreview ? 'Hide Preview' : 'Preview' }}
            </Button>

            <div ref="configMenuRoot" class="relative">
              <Button
                :variant="showConfigPopover ? 'secondary' : 'outline'"
                size="icon"
                class="h-7 w-7"
                title="Editor settings"
                :aria-expanded="showConfigPopover"
                @click.stop="showConfigPopover = !showConfigPopover"
              >
                <HugeiconsIcon :icon="Settings01Icon" class="w-3.5 h-3.5" />
              </Button>

              <div
                v-if="showConfigPopover"
                class="absolute right-0 top-full z-50 mt-1.5 w-48 rounded-lg border border-border bg-card p-2 shadow-xl space-y-2 text-[11px]"
                @pointerdown.stop
                @click.stop
              >
                <div class="px-1 pb-1 text-[10px] font-medium text-muted-foreground border-b border-border/60">
                  Editor config
                </div>
                <label class="flex items-center justify-between gap-2 px-1 py-0.5 rounded hover:bg-muted/60 cursor-pointer">
                  <span class="text-foreground">Show minimap</span>
                  <input
                    type="checkbox"
                    :checked="showMap"
                    @change="toggleMinimap"
                    class="h-3.5 w-3.5 rounded border-border accent-primary cursor-pointer"
                  />
                </label>
                <label class="flex items-center justify-between gap-2 px-1 py-0.5 rounded hover:bg-muted/60 cursor-pointer">
                  <span class="text-foreground">Auto save</span>
                  <input
                    type="checkbox"
                    :checked="autoSave"
                    @change="toggleAutoSave"
                    class="h-3.5 w-3.5 rounded border-border accent-primary cursor-pointer"
                  />
                </label>
                <label class="flex items-center justify-between gap-2 px-1 py-0.5 rounded hover:bg-muted/60 cursor-pointer">
                  <span class="text-foreground">Word wrap</span>
                  <input
                    type="checkbox"
                    :checked="wordWrap"
                    @change="toggleWordWrap"
                    class="h-3.5 w-3.5 rounded border-border accent-primary cursor-pointer"
                  />
                </label>
              </div>
            </div>

            <Button
              variant="default"
              size="sm"
              class="h-7 text-[11px]"
              :disabled="saving || !isDirty"
              @click="saveFile"
              title="Save (Ctrl+S)"
            >
              {{ saving ? 'Saving…' : 'Save' }}
            </Button>
            <Button variant="ghost" size="icon" class="h-7 w-7 text-muted-foreground hover:text-foreground" @click="emit('close')">
              <HugeiconsIcon :icon="Cancel01Icon" class="w-3.5 h-3.5" />
            </Button>
          </div>
        </div>

        <div v-if="editorError" class="px-4 py-2 bg-destructive/10 border-b border-destructive/30 text-[11px] text-destructive shrink-0">
          {{ editorError }}
        </div>

        <div class="flex-1 min-h-0 w-full overflow-hidden flex">
          <div
            ref="editorHost"
            class="h-full min-h-0 overflow-hidden"
            :class="showPreview && previewKind ? 'w-1/2 border-r border-border' : 'w-full'"
          ></div>
          <div
            v-if="showPreview && previewKind"
            class="w-1/2 h-full overflow-auto p-4 bg-background text-xs text-foreground"
          >
            <div v-if="previewKind === 'markdown'" v-html="markdownHtml"></div>
            <div v-else-if="previewKind === 'json' && jsonPreview">
              <div v-if="!jsonPreview.ok" class="mb-2 text-[11px] text-destructive">{{ jsonPreview.error }}</div>
              <pre class="font-mono text-[11px] whitespace-pre-wrap">{{ jsonPreview.formatted }}</pre>
            </div>
            <div v-else-if="previewKind === 'csv'" class="overflow-auto">
              <table class="w-full border-collapse text-[11px] font-mono">
                <tr v-for="(row, ri) in csvRows" :key="ri" :class="ri === 0 ? 'bg-muted/60 font-semibold' : 'border-t border-border/60'">
                  <td v-for="(cell, ci) in row" :key="ci" class="px-2 py-1 border-r border-border/40 whitespace-nowrap">
                    {{ cell }}
                  </td>
                </tr>
              </table>
            </div>
          </div>
        </div>
      </div>
    </div>
  </Teleport>
</template>
