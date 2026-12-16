import { describe, it, expect } from 'vitest'
import { detectPreviewKind, formatJsonPreview, parseCsvRows, renderMarkdownHtml } from './useFilePreview'

describe('useFilePreview', () => {
  it('detects preview kinds and formats markdown, json, and csv safely', () => {
    expect(detectPreviewKind('README.md')).toBe('markdown')
    expect(detectPreviewKind('package.json')).toBe('json')
    expect(detectPreviewKind('metrics.csv')).toBe('csv')
    expect(detectPreviewKind('main.rs')).toBeNull()

    const html = renderMarkdownHtml('# Title\n<script>alert(1)</script>')
    expect(html).toContain('<h1')
    expect(html).not.toContain('<script>')

    const jsonRes = formatJsonPreview('{"a":1,"b":2}')
    expect(jsonRes.ok).toBe(true)
    expect(jsonRes.formatted).toContain('"a": 1')

    const rows = parseCsvRows('name,role\n"Nio, Lab",admin')
    expect(rows).toEqual([
      ['name', 'role'],
      ['Nio, Lab', 'admin'],
    ])
  })
})
