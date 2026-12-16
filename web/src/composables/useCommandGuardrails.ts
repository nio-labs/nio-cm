import type { DeskRole } from '../types'

export interface GuardrailMatch {
  ruleId: string
  severity: 'critical' | 'warning'
  title: string
  reason: string
  command: string
}

interface GuardrailRule {
  id: string
  severity: 'critical' | 'warning'
  title: string
  reason: string
  pattern: RegExp
  prodOnly?: boolean
}

const RULES: GuardrailRule[] = [
  {
    id: 'rm-rf',
    severity: 'critical',
    title: 'Recursive Force Delete',
    reason: 'Deletes files and directories recursively without confirmation.',
    pattern: /(^|\s|;|&|\|)rm\s+(-[a-z]*r[a-z]*f|-[a-z]*f[a-z]*r|--recursive\s+--force)\b/i,
  },
  {
    id: 'git-force-push',
    severity: 'critical',
    title: 'Git Force Push',
    reason: 'Can overwrite remote branch history for collaborators.',
    pattern: /\bgit\s+push\b.*(\s--force\b|\s-f\b|\s--force-with-lease\b)/i,
  },
  {
    id: 'git-reset-hard',
    severity: 'critical',
    title: 'Destructive Git Reset / Clean',
    reason: 'Permanently discards uncommitted working tree changes.',
    pattern: /\bgit\s+(reset\s+--hard|clean\s+-[a-z]*f)/i,
  },
  {
    id: 'sql-drop',
    severity: 'critical',
    title: 'Destructive SQL Statement',
    reason: 'Drops or truncates database tables or schemas.',
    pattern: /\b(drop\s+(table|database|schema)|truncate\s+table)\b/i,
  },
  {
    id: 'docker-prune',
    severity: 'critical',
    title: 'Docker Prune / Volume Removal',
    reason: 'Removes unused containers, images, or persistent volumes.',
    pattern: /\bdocker\s+(system\s+prune|volume\s+(rm|prune))\b/i,
  },
  {
    id: 'k8s-delete',
    severity: 'critical',
    title: 'Kubernetes / Helm Delete',
    reason: 'Deletes cluster workloads or releases.',
    pattern: /\b(kubectl\s+delete|helm\s+(uninstall|delete))\b/i,
  },
  {
    id: 'prod-service-change',
    severity: 'warning',
    title: 'Production Service / Publish Action',
    reason: 'Modifies or publishes directly from a Prod/Staging Desk.',
    pattern: /\b(git\s+push|docker\s+compose\s+down|systemctl\s+(restart|stop)|npm\s+publish|cargo\s+publish)\b/i,
    prodOnly: true,
  },
]

export function detectDangerousCommand(
  command: string,
  deskRole?: DeskRole
): GuardrailMatch | null {
  const trimmed = command.trim()
  if (!trimmed) return null
  const isProtectedDesk = deskRole === 'prod' || deskRole === 'staging'

  for (const rule of RULES) {
    if (rule.prodOnly && !isProtectedDesk) continue
    if (rule.pattern.test(trimmed)) {
      return {
        ruleId: rule.id,
        severity: rule.severity,
        title: rule.title,
        reason: rule.reason,
        command: trimmed,
      }
    }
  }
  return null
}
