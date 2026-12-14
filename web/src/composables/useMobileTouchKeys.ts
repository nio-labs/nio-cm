export type TouchKeyId =
  | 'esc'
  | 'tab'
  | 'up'
  | 'down'
  | 'left'
  | 'right'
  | 'enter'
  | 'pipe'
  | 'slash'
  | 'tilde'
  | 'dash'
  | 'ctrl_c'
  | 'ctrl_d'
  | 'ctrl_z'
  | 'ctrl_l'
  | 'ctrl_r'
  | 'a'
  | 'c'
  | 'd'
  | 'e'
  | 'l'
  | 'r'
  | 'z'

const FIXED_SEQUENCES: Record<string, string> = {
  esc: '\x1b',
  tab: '\t',
  up: '\x1b[A',
  down: '\x1b[B',
  right: '\x1b[C',
  left: '\x1b[D',
  enter: '\r',
  pipe: '|',
  slash: '/',
  tilde: '~',
  dash: '-',
  ctrl_c: '\x03',
  ctrl_d: '\x04',
  ctrl_z: '\x1a',
  ctrl_l: '\x0c',
  ctrl_r: '\x12',
}

/**
 * Encode a mobile touch accessory key (with optional sticky Ctrl modifier)
 * into the raw terminal escape sequence or control character.
 */
export function encodeTouchKey(key: TouchKeyId, ctrlActive = false): string {
  if (key in FIXED_SEQUENCES) {
    return FIXED_SEQUENCES[key]
  }
  if (key.length === 1 && key >= 'a' && key <= 'z') {
    if (ctrlActive) {
      return String.fromCharCode(key.charCodeAt(0) - 96)
    }
    return key
  }
  return ''
}

/**
 * Return the adjacent pane ID when cycling left (-1) or right (+1) on mobile.
 */
export function nextPaneIdByDelta(
  paneIds: string[],
  currentId: string | null,
  delta: -1 | 1
): string | null {
  if (paneIds.length === 0) return null
  const idx = currentId ? paneIds.indexOf(currentId) : -1
  if (idx === -1) return paneIds[0]
  const nextIdx = (idx + delta + paneIds.length) % paneIds.length
  return paneIds[nextIdx] ?? null
}
