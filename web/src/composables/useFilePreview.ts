export type FilePreviewKind = 'markdown' | 'json' | 'csv'

export function detectPreviewKind(filePath: string): FilePreviewKind | null {
  const lower = filePath.toLowerCase()
  if (lower.endsWith('.md') || lower.endsWith('.markdown')) return 'markdown'
  if (lower.endsWith('.json') || lower.endsWith('.jsonc')) return 'json'
  if (lower.endsWith('.csv') || lower.endsWith('.tsv')) return 'csv'
  return null
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

function formatInlineMarkdown(escaped: string): string {
  return escaped
    .replace(/`([^`]+)`/g, '<code class="px-1 py-0.5 rounded bg-muted font-mono text-[11px]">$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\*([^*]+)\*/g, '<em>$1</em>')
    .replace(
      /\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g,
      '<a href="$2" target="_blank" rel="noopener noreferrer" class="text-primary underline">$1</a>'
    )
}

export function renderMarkdownHtml(raw: string): string {
  const lines = raw.replace(/\r\n/g, '\n').split('\n')
  const out: string[] = []
  let inCode = false
  let inList = false

  for (const line of lines) {
    if (line.trim().startsWith('```')) {
      if (inList) {
        out.push('</ul>')
        inList = false
      }
      if (!inCode) {
        inCode = true
        out.push('<pre class="rounded bg-muted/60 border border-border p-2.5 font-mono text-[11px] overflow-x-auto my-2"><code>')
      } else {
        inCode = false
        out.push('</code></pre>')
      }
      continue
    }

    if (inCode) {
      out.push(`${escapeHtml(line)}\n`)
      continue
    }

    const trimmed = line.trim()
    if (!trimmed) {
      if (inList) {
        out.push('</ul>')
        inList = false
      }
      continue
    }

    if (/^[-*]\s+/.test(trimmed)) {
      if (!inList) {
        out.push('<ul class="list-disc pl-5 space-y-0.5 my-1.5">')
        inList = true
      }
      out.push(`<li>${formatInlineMarkdown(escapeHtml(trimmed.replace(/^[-*]\s+/, '')))}</li>`)
      continue
    }

    if (inList) {
      out.push('</ul>')
      inList = false
    }

    if (trimmed.startsWith('### ')) {
      out.push(`<h3 class="text-sm font-semibold mt-3 mb-1">${formatInlineMarkdown(escapeHtml(trimmed.slice(4)))}</h3>`)
    } else if (trimmed.startsWith('## ')) {
      out.push(`<h2 class="text-base font-semibold mt-3 mb-1 border-b border-border pb-1">${formatInlineMarkdown(escapeHtml(trimmed.slice(3)))}</h2>`)
    } else if (trimmed.startsWith('# ')) {
      out.push(`<h1 class="text-lg font-bold mt-2 mb-2 border-b border-border pb-1">${formatInlineMarkdown(escapeHtml(trimmed.slice(2)))}</h1>`)
    } else if (trimmed.startsWith('> ')) {
      out.push(`<blockquote class="border-l-2 border-primary/50 pl-3 text-muted-foreground italic my-1.5">${formatInlineMarkdown(escapeHtml(trimmed.slice(2)))}</blockquote>`)
    } else {
      out.push(`<p class="my-1 leading-relaxed">${formatInlineMarkdown(escapeHtml(trimmed))}</p>`)
    }
  }

  if (inList) out.push('</ul>')
  if (inCode) out.push('</code></pre>')
  return out.join('\n')
}

export function formatJsonPreview(raw: string): { ok: boolean; formatted: string; error?: string } {
  try {
    const parsed = JSON.parse(raw)
    return { ok: true, formatted: JSON.stringify(parsed, null, 2) }
  } catch (e: any) {
    return { ok: false, formatted: raw, error: e?.message || 'Invalid JSON' }
  }
}

export function parseCsvRows(raw: string, delimiter = ','): string[][] {
  const rows: string[][] = []
  for (const line of raw.replace(/\r\n/g, '\n').split('\n')) {
    if (!line.trim()) continue
    const cells: string[] = []
    let cur = ''
    let inQuotes = false
    for (let i = 0; i < line.length; i++) {
      const ch = line[i]
      if (ch === '"') {
        if (inQuotes && line[i + 1] === '"') {
          cur += '"'
          i++
        } else {
          inQuotes = !inQuotes
        }
      } else if (ch === delimiter && !inQuotes) {
        cells.push(cur.trim())
        cur = ''
      } else {
        cur += ch
      }
    }
    cells.push(cur.trim())
    rows.push(cells)
  }
  return rows.slice(0, 200)
}
