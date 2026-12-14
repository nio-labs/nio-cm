#!/usr/bin/env node
import { execSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'

const tag = process.argv[2] || process.env.GITHUB_REF_NAME || 'HEAD'
const outFile = process.argv[3] || ''
const repo = process.env.GITHUB_REPOSITORY || 'nio-labs/nio-cm'

function git(cmd) {
  return execSync(`git ${cmd}`, { encoding: 'utf8' }).trim()
}

let prevTag = ''
try {
  prevTag = git(`describe --tags --abbrev=0 "${tag}^"`)
} catch {
  prevTag = ''
}

const range = prevTag ? `${prevTag}..${tag}` : tag
let rawCommits = ''
try {
  rawCommits = git(`log ${range} --pretty=format:"%h|%s" --no-merges`)
} catch {
  rawCommits = ''
}

const groups = {
  feat: [],
  fix: [],
  perf: [],
  other: [],
}

for (const line of rawCommits.split('\n').filter(Boolean)) {
  const sep = line.indexOf('|')
  if (sep === -1) continue
  const hash = line.slice(0, sep)
  const subject = line.slice(sep + 1).trim()
  if (/^feat(\([^)]+\))?:/i.test(subject)) groups.feat.push(`- ${subject} (\`${hash}\`)`)
  else if (/^(fix|security)(\([^)]+\))?:/i.test(subject)) groups.fix.push(`- ${subject} (\`${hash}\`)`)
  else if (/^(perf|refactor|style)(\([^)]+\))?:/i.test(subject)) groups.perf.push(`- ${subject} (\`${hash}\`)`)
  else groups.other.push(`- ${subject} (\`${hash}\`)`)
}

const sections = []
sections.push(`## NioCM ${tag}`)
sections.push('')

if (groups.feat.length) {
  sections.push('### Features')
  sections.push(...groups.feat, '')
}
if (groups.fix.length) {
  sections.push('### Fixes & Security')
  sections.push(...groups.fix, '')
}
if (groups.perf.length) {
  sections.push('### Performance & Code Quality')
  sections.push(...groups.perf, '')
}
if (groups.other.length) {
  sections.push('### Tests, CI & Maintenance')
  sections.push(...groups.other, '')
}

sections.push('### Quick Install / Upgrade')
sections.push('```bash')
sections.push('# Desktop App + CLI (macOS & Linux)')
sections.push('curl -fsSL https://raw.githubusercontent.com/nio-labs/nio-cm/main/install.sh | bash')
sections.push('')
sections.push('# Instant Run (Zero-Install)')
sections.push('npx @nio-labs/nio-cm')
sections.push('```')
sections.push('')
sections.push('### Binary Verification')
sections.push('All CLI binaries include checksums in `SHA256SUMS`:')
sections.push('```bash')
sections.push('sha256sum -c SHA256SUMS --ignore-missing')
sections.push('```')
sections.push('')

if (prevTag) {
  sections.push(`**Full Changelog**: https://github.com/${repo}/compare/${prevTag}...${tag}`)
}

const markdown = `${sections.join('\n').trim()}\n`
if (outFile) {
  writeFileSync(outFile, markdown, 'utf8')
} else {
  process.stdout.write(markdown)
}
