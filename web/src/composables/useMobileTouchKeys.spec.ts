import { describe, expect, it } from 'vitest'
import { encodeTouchKey, nextPaneIdByDelta } from './useMobileTouchKeys'

describe('encodeTouchKey', () => {
  it('encodes standard navigation and shell keys', () => {
    expect(encodeTouchKey('esc')).toBe('\x1b')
    expect(encodeTouchKey('tab')).toBe('\t')
    expect(encodeTouchKey('up')).toBe('\x1b[A')
    expect(encodeTouchKey('down')).toBe('\x1b[B')
    expect(encodeTouchKey('right')).toBe('\x1b[C')
    expect(encodeTouchKey('left')).toBe('\x1b[D')
    expect(encodeTouchKey('enter')).toBe('\r')
    expect(encodeTouchKey('pipe')).toBe('|')
    expect(encodeTouchKey('slash')).toBe('/')
    expect(encodeTouchKey('tilde')).toBe('~')
    expect(encodeTouchKey('dash')).toBe('-')
  })

  it('encodes direct and sticky Ctrl combinations', () => {
    expect(encodeTouchKey('ctrl_c')).toBe('\x03')
    expect(encodeTouchKey('ctrl_d')).toBe('\x04')
    expect(encodeTouchKey('ctrl_z')).toBe('\x1a')
    expect(encodeTouchKey('ctrl_l')).toBe('\x0c')
    expect(encodeTouchKey('ctrl_r')).toBe('\x12')

    expect(encodeTouchKey('c', true)).toBe('\x03')
    expect(encodeTouchKey('a', true)).toBe('\x01')
    expect(encodeTouchKey('e', true)).toBe('\x05')
    expect(encodeTouchKey('c', false)).toBe('c')
  })
})

describe('nextPaneIdByDelta', () => {
  it('wraps cleanly across panes and handles empty lists', () => {
    expect(nextPaneIdByDelta([], 'p1', 1)).toBeNull()
    expect(nextPaneIdByDelta(['p1', 'p2', 'p3'], 'p1', -1)).toBe('p3')
    expect(nextPaneIdByDelta(['p1', 'p2', 'p3'], 'p3', 1)).toBe('p1')
    expect(nextPaneIdByDelta(['p1', 'p2', 'p3'], 'missing', 1)).toBe('p1')
  })
})
