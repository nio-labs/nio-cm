import { describe, it, expect } from 'vitest'
import { detectDangerousCommand } from './useCommandGuardrails'

describe('useCommandGuardrails', () => {
  it('detects destructive commands and prod-desk actions', () => {
    expect(detectDangerousCommand('rm -rf /tmp/test', 'local')?.ruleId).toBe('rm-rf')
    expect(detectDangerousCommand('git push origin main --force', 'dev')?.ruleId).toBe('git-force-push')
    expect(detectDangerousCommand('DROP TABLE users;', 'local')?.ruleId).toBe('sql-drop')

    expect(detectDangerousCommand('git push origin main', 'local')).toBeNull()
    expect(detectDangerousCommand('git push origin main', 'prod')?.ruleId).toBe('prod-service-change')
  })
})
