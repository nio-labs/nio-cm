<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useMediaQuery } from '@vueuse/core'
import { useGridStore } from '../../stores/gridStore'
import { useSettingsStore } from '../../stores/settingsStore'
import { useWebSocket } from '../../composables/useWebSocket'
import { nextPaneIdByDelta } from '../../composables/useMobileTouchKeys'
import TerminalPane from './TerminalPane.vue'
import AppStreamPane from './AppStreamPane.vue'
import MobileTouchBar from './MobileTouchBar.vue'
import PanePreviewDrawer from './PanePreviewDrawer.vue'
import Button from '../ui/Button.vue'
import { CpuChipIcon, CommandLineIcon, SparklesIcon } from '@heroicons/vue/24/outline'

const gridStore = useGridStore()
const settingsStore = useSettingsStore()
const ws = useWebSocket()
const isMobile = useMediaQuery('(max-width: 767px)')
const activeMobilePaneId = computed(() => {
  const focused = gridStore.focusedPaneId
  if (focused && gridStore.activePanes.some((p) => p.id === focused)) {
    return focused
  }
  return gridStore.activePanes[0]?.id ?? null
})
const activeMobilePane = computed(
  () => gridStore.activePanes.find((p) => p.id === activeMobilePaneId.value) ?? null
)

function sendMobileKey(seq: string) {
  const pane = activeMobilePane.value
  if (!pane?.sessionId) return
  ws.sendCommand(
    'pty_write',
    { sessionId: pane.sessionId, data: seq },
    pane.deskId || 'local'
  ).catch(() => {})
}

async function pasteToMobilePane() {
  const pane = activeMobilePane.value
  if (!pane?.sessionId || !navigator.clipboard?.readText) return
  try {
    const text = await navigator.clipboard.readText()
    if (!text) return
    await ws.sendCommand(
      'pty_write',
      { sessionId: pane.sessionId, data: text },
      pane.deskId || 'local'
    )
  } catch {}
}

function focusMobilePane() {
  if (!activeMobilePaneId.value) return
  window.dispatchEvent(
    new CustomEvent('nio:focus-pane', { detail: { paneId: activeMobilePaneId.value } })
  )
}

function switchMobilePane(delta: -1 | 1) {
  const nextId = nextPaneIdByDelta(
    gridStore.activePanes.map((p) => p.id),
    activeMobilePaneId.value,
    delta
  )
  if (nextId) {
    gridStore.setFocused(nextId)
  }
}

let mobileTouchStartX = 0
let mobileTouchStartY = 0

function onMobileTouchStart(e: TouchEvent) {
  if (e.touches.length !== 1) return
  mobileTouchStartX = e.touches[0].clientX
  mobileTouchStartY = e.touches[0].clientY
}

function onMobileTouchEnd(e: TouchEvent) {
  if (gridStore.activePanes.length <= 1 || e.changedTouches.length !== 1) return
  const dx = e.changedTouches[0].clientX - mobileTouchStartX
  const dy = e.changedTouches[0].clientY - mobileTouchStartY
  if (Math.abs(dx) >= 72 && Math.abs(dx) > Math.abs(dy) * 2) {
    switchMobilePane(dx < 0 ? 1 : -1)
  }
}
const gridElement = ref<HTMLElement | null>(null)
const columnDividerPositions = ref<number[]>([])
const rowDividerPositions = ref<Array<{ left: number; top: number; width: number }>>([])
const isResizing = ref(false)
const COLUMN_GAP = 6
const ROW_GAP = 6
const MIN_PANE_WIDTH = 370
const MIN_PANE_HEIGHT = 250
let gridResizeObserver: ResizeObserver | null = null

function getTrackSizes(axis: 'columns' | 'rows', count: number) {
  const saved = gridStore.activeSplitRatio[axis]
  if (saved.length === count && saved.every((size) => Number.isFinite(size) && size > 0)) {
    const total = saved.reduce((sum, size) => sum + size, 0)
    return saved.map((size) => size / total)
  }
  return Array.from({ length: count }, () => 1 / count)
}

const columnSizes = computed(() => getTrackSizes('columns', gridStore.gridColumns))
const rowCount = computed(() => Math.ceil(gridStore.activePanes.length / gridStore.gridColumns) || 1)
const rowSizes = computed(() => getTrackSizes('rows', rowCount.value))

const gridStyle = computed(() => {
  if (gridStore.zoomedPaneId) {
    return {
      display: 'grid',
      gridTemplateColumns: '1fr',
      gridTemplateRows: '1fr',
    }
  }

  const cols = gridStore.gridColumns
  const count = gridStore.activePanes.length
  const rows = Math.ceil(count / cols) || 1
  const columnGapTotal = COLUMN_GAP * (cols - 1)
  const rowGapTotal = ROW_GAP * (rows - 1)

  return {
    display: 'grid',
    gridTemplateColumns: columnSizes.value
      .map((size) => `minmax(${MIN_PANE_WIDTH}px, calc(${size * 100}% - ${size * columnGapTotal}px))`)
      .join(' '),
    gridTemplateRows: rowSizes.value
      .map((size) => `minmax(${MIN_PANE_HEIGHT}px, calc(${size * 100}% - ${size * rowGapTotal}px))`)
      .join(' '),
    columnGap: `${COLUMN_GAP}px`,
    rowGap: `${ROW_GAP}px`,
    minWidth: `${cols * MIN_PANE_WIDTH + columnGapTotal}px`,
    minHeight: `${rows * MIN_PANE_HEIGHT + rowGapTotal}px`,
  }
})

function getPaneStyle(idx: number) {
  const count = gridStore.activePanes.length
  const cols = gridStore.gridColumns
  const rows = Math.ceil(count / cols) || 1
  const extraCells = (cols * rows) - count

  if (idx === 0 && extraCells > 0) {
    return { gridRow: `span ${1 + extraCells}` }
  }
  return {}
}

function paneElement(index: number) {
  return gridElement.value?.querySelector<HTMLElement>(`[data-pane-index="${index}"]`) ?? null
}

function hasSpanningPane() {
  return gridStore.gridColumns * rowCount.value > gridStore.activePanes.length
}

function renderedTrackSizes(axis: 'columns' | 'rows', count: number) {
  const spansRows = hasSpanningPane()
  const sizes = Array.from({ length: count }, (_, trackIndex) => {
    const paneIndex = axis === 'columns'
      ? trackIndex
      : spansRows
        ? 1 + trackIndex * (gridStore.gridColumns - 1)
        : trackIndex * gridStore.gridColumns
    const rect = paneElement(paneIndex)?.getBoundingClientRect()
    return rect ? (axis === 'columns' ? rect.width : rect.height) : 0
  })
  const total = sizes.reduce((sum, size) => sum + size, 0)
  return total > 0 ? sizes.map((size) => size / total) : getTrackSizes(axis, count)
}

function updateDividerPositions() {
  const gridRect = gridElement.value?.getBoundingClientRect()
  if (!gridRect) return

  columnDividerPositions.value = Array.from({ length: Math.max(0, gridStore.gridColumns - 1) }, (_, index) => {
    const left = paneElement(index)?.getBoundingClientRect()
    const right = paneElement(index + 1)?.getBoundingClientRect()
    return left && right ? (left.right + right.left) / 2 - gridRect.left : 0
  })

  const spansRows = hasSpanningPane()
  rowDividerPositions.value = Array.from({ length: Math.max(0, rowCount.value - 1) }, (_, index) => {
    const firstPaneIndex = spansRows ? 1 + index * (gridStore.gridColumns - 1) : index * gridStore.gridColumns
    const nextPaneIndex = spansRows ? firstPaneIndex + gridStore.gridColumns - 1 : firstPaneIndex + gridStore.gridColumns
    const upper = paneElement(firstPaneIndex)?.getBoundingClientRect()
    const lower = paneElement(nextPaneIndex)?.getBoundingClientRect()
    const left = spansRows && upper ? upper.left - gridRect.left : 0
    return {
      left,
      top: upper && lower ? (upper.bottom + lower.top) / 2 - gridRect.top : 0,
      width: gridRect.width - left,
    }
  })
}

watch([columnSizes, rowSizes, () => gridStore.activePanes.length], async () => {
  await nextTick()
  requestAnimationFrame(updateDividerPositions)
}, { flush: 'post' })

watch(gridElement, (element) => {
  gridResizeObserver?.disconnect()
  if (element) {
    gridResizeObserver = new ResizeObserver(updateDividerPositions)
    gridResizeObserver.observe(element)
    requestAnimationFrame(updateDividerPositions)
  }
}, { flush: 'post' })

onMounted(() => requestAnimationFrame(updateDividerPositions))

onBeforeUnmount(() => gridResizeObserver?.disconnect())

function startResize(axis: 'columns' | 'rows', dividerIndex: number, event: PointerEvent) {
  if (!gridElement.value) return
  event.preventDefault()
  event.stopPropagation()

  const bounds = gridElement.value.getBoundingClientRect()
  const trackCount = axis === 'columns' ? gridStore.gridColumns : rowCount.value
  const initialSizes = renderedTrackSizes(axis, trackCount)
  const before = initialSizes.slice(0, dividerIndex).reduce((sum, size) => sum + size, 0)
  const adjacentTotal = initialSizes[dividerIndex] + initialSizes[dividerIndex + 1]
  const dimension = axis === 'columns' ? bounds.width : bounds.height
  const gap = axis === 'columns' ? COLUMN_GAP : ROW_GAP
  const usableDimension = dimension - gap * (trackCount - 1)
  const minTrackSize = axis === 'columns' ? MIN_PANE_WIDTH : MIN_PANE_HEIGHT
  const minAdjacent = Math.min(minTrackSize / usableDimension, adjacentTotal / 2)

  const onMove = (moveEvent: PointerEvent) => {
    const coordinate = axis === 'columns' ? moveEvent.clientX - bounds.left : moveEvent.clientY - bounds.top
    const cumulative = (coordinate - gap * (dividerIndex + 0.5)) / usableDimension
    const firstSize = Math.min(adjacentTotal - minAdjacent, Math.max(minAdjacent, cumulative - before))
    const nextSizes = [...initialSizes]
    nextSizes[dividerIndex] = firstSize
    nextSizes[dividerIndex + 1] = adjacentTotal - firstSize
    gridStore.setSplitSizes(axis, nextSizes)
  }

  const onUp = () => {
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    window.removeEventListener('pointercancel', onUp)
    document.body.style.cursor = ''
    isResizing.value = false
  }

  isResizing.value = true
  document.body.style.cursor = axis === 'columns' ? 'col-resize' : 'row-resize'
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp, { once: true })
  window.addEventListener('pointercancel', onUp, { once: true })
}
</script>

<template>
  <div class="flex-1 w-full h-full min-h-0 bg-background p-1.5 overflow-auto relative select-none">
    <!-- Zoomed Pane View -->
    <template v-if="gridStore.zoomedPaneId">
      <div class="w-full h-full" :style="{ minWidth: `${MIN_PANE_WIDTH}px`, minHeight: `${MIN_PANE_HEIGHT}px` }">
        <template v-for="(pane, idx) in gridStore.activePanes" :key="pane.id">
          <TerminalPane 
            v-if="pane.id === gridStore.zoomedPaneId" 
            :pane="pane" 
            :index="idx" 
          />
        </template>
      </div>
    </template>

    <!-- Mobile 1-Pane Deck (< 768px) -->
    <template v-else-if="isMobile && gridStore.activePanes.length > 0">
      <div class="flex flex-col w-full h-full min-h-0 gap-1.5">
        <div class="flex items-center gap-1 overflow-x-auto pb-0.5 shrink-0 no-scrollbar">
          <button
            v-for="(pane, idx) in gridStore.activePanes"
            :key="`mob-tab-${pane.id}`"
            type="button"
            @click="gridStore.setFocused(pane.id)"
            class="px-2.5 py-1 rounded-md text-[11px] font-medium whitespace-nowrap border transition-colors shrink-0"
            :class="
              pane.id === activeMobilePaneId
                ? 'bg-primary text-primary-foreground border-primary shadow-xs'
                : 'bg-card text-muted-foreground border-border hover:text-foreground'
            "
          >
            #{{ pane.sequenceId || idx + 1 }} {{ pane.title }}
          </button>
          <button
            type="button"
            @click="gridStore.addShellPane()"
            class="px-2 py-1 rounded-md text-[11px] font-medium border border-dashed border-border text-muted-foreground hover:text-foreground shrink-0"
            title="New Shell Pane"
          >
            +
          </button>
        </div>

        <div
          class="flex-1 min-h-0 w-full relative"
          @touchstart.passive="onMobileTouchStart"
          @touchend.passive="onMobileTouchEnd"
        >
          <component
            :is="pane.kind === 'app-stream' ? AppStreamPane : TerminalPane"
            v-for="(pane, idx) in gridStore.activePanes"
            v-show="pane.id === activeMobilePaneId"
            :key="pane.id"
            :pane="pane"
            :index="idx"
            class="w-full h-full"
          />
        </div>

        <MobileTouchBar
          :has-session="Boolean(activeMobilePane?.sessionId)"
          :pane-count="gridStore.activePanes.length"
          @send-key="sendMobileKey"
          @paste-clipboard="pasteToMobilePane"
          @focus-terminal="focusMobilePane"
          @switch-pane="switchMobilePane"
        />
      </div>
    </template>

    <!-- Normal Grid View -->
    <template v-else-if="gridStore.activePanes.length > 0">
      <div ref="gridElement" :style="gridStyle" class="relative w-full h-full">
        <component
          :is="pane.kind === 'app-stream' ? AppStreamPane : TerminalPane"
          v-for="(pane, idx) in gridStore.activePanes"
          :key="pane.id"
          :pane="pane"
          :index="idx"
          :style="getPaneStyle(idx)"
        />

        <div
          v-for="dividerIndex in Math.max(0, gridStore.gridColumns - 1)"
          :key="`column-divider-${dividerIndex}`"
          class="absolute top-0 bottom-0 z-20 flex w-2 -translate-x-1/2 cursor-col-resize touch-none items-center justify-center bg-transparent group"
          :style="{ left: `${columnDividerPositions[dividerIndex - 1]}px` }"
          @pointerdown="startResize('columns', dividerIndex - 1, $event)"
        >
          <span :class="['h-full w-px bg-primary transition-opacity group-hover:opacity-100', isResizing ? 'opacity-100' : 'opacity-0']" />
        </div>

        <div
          v-for="dividerIndex in Math.max(0, rowCount - 1)"
          :key="`row-divider-${dividerIndex}`"
          class="absolute z-20 flex h-2 cursor-row-resize touch-none items-center justify-center bg-transparent group -translate-y-1/2"
          :style="{
            left: `${rowDividerPositions[dividerIndex - 1]?.left ?? 0}px`,
            top: `${rowDividerPositions[dividerIndex - 1]?.top ?? 0}px`,
            width: `${rowDividerPositions[dividerIndex - 1]?.width ?? 0}px`
          }"
          @pointerdown="startResize('rows', dividerIndex - 1, $event)"
        >
          <span :class="['h-px w-full bg-primary transition-opacity group-hover:opacity-100', isResizing ? 'opacity-100' : 'opacity-0']" />
        </div>
      </div>
    </template>

    <!-- Empty State -->
    <template v-else>
      <div class="h-full w-full flex flex-col items-center justify-center text-center p-6 space-y-4">
        <div class="h-16 w-16 rounded-2xl bg-[#008080]/10 border border-[#008080]/30 flex items-center justify-center text-primary shadow-inner">
          <CpuChipIcon class="w-8 h-8 animate-pulse text-[#008080]" />
        </div>

        <div class="space-y-1 max-w-sm">
          <h3 class="text-base font-normal text-foreground">Welcome to NioCM</h3>
          <p class="text-xs text-muted-foreground leading-relaxed">
            The Agentic Terminal. Spawn a multi-pane grid with {{ settingsStore.activeAgentLabel }} at the heart of your workflow.
          </p>
        </div>

        <div class="flex items-center gap-2 pt-2">
          <Button 
            variant="default" 
            size="sm" 
            @click="gridStore.addAgentPane()"
            class="gap-1.5 shadow-md"
          >
            <SparklesIcon class="w-3.5 h-3.5" />
            Launch {{ settingsStore.activeAgentLabel }} Agent
          </Button>

          <Button 
            variant="outline" 
            size="sm" 
            @click="gridStore.addShellPane()"
            class="gap-1.5"
          >
            <CommandLineIcon class="w-3.5 h-3.5" />
            Standard Shell
          </Button>
        </div>

        <div class="pt-6 flex items-center gap-4 text-[11px] text-muted-foreground/80">
          <span><kbd class="px-1.5 py-0.5 bg-muted rounded font-mono text-[10px]">Alt + N</kbd> New Pane</span>
          <span><kbd class="px-1.5 py-0.5 bg-muted rounded font-mono text-[10px]">Alt + Arrows</kbd> Swap</span>
          <span><kbd class="px-1.5 py-0.5 bg-muted rounded font-mono text-[10px]">Alt + Shift + Arrows</kbd> Navigate</span>
        </div>
      </div>
    </template>

    <PanePreviewDrawer
      v-if="gridStore.activePreview"
      :target="gridStore.activePreview.target"
      :deskId="gridStore.activePreview.deskId"
      @close="gridStore.closePreview()"
    />
  </div>
</template>
