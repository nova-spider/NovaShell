export type HighlightColor = 'red' | 'amber' | 'green' | 'cyan' | 'magenta'

export interface HighlightRule {
  id: string
  label: string
  pattern: string
  color: HighlightColor
  enabled: boolean
}

export const defaultHighlightRules: HighlightRule[] = [
  {
    id: 'error',
    label: '错误 / 异常',
    pattern: '\\b(?:ERROR|FATAL|CRITICAL|PANIC|Exception|Traceback|FAILED)\\b',
    color: 'red',
    enabled: true,
  },
  {
    id: 'warn',
    label: '警告',
    pattern: '\\b(?:WARN|WARNING|DEPRECATED)\\b',
    color: 'amber',
    enabled: true,
  },
  {
    id: 'success',
    label: '成功 / 就绪',
    pattern: '\\b(?:SUCCESS|READY|PASSED|STARTED|ACTIVE)\\b',
    color: 'green',
    enabled: true,
  },
  {
    id: 'ip',
    label: 'IPv4 地址',
    pattern: '\\b(?:\\d{1,3}\\.){3}\\d{1,3}(?::\\d{1,5})?\\b',
    color: 'cyan',
    enabled: true,
  },
]

const COLOR_ANSI: Record<HighlightColor, string> = {
  red: '\x1b[1;31m',
  amber: '\x1b[1;33m',
  green: '\x1b[1;32m',
  cyan: '\x1b[36m',
  magenta: '\x1b[1;35m',
}

interface CompiledRule {
  re: RegExp
  code: string
}

const ANSI_TOKEN = /(\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_]))/g

function compileHighlightRules(rules: HighlightRule[]): CompiledRule[] {
  const out: CompiledRule[] = []
  for (const r of rules) {
    if (!r.enabled || !r.pattern || r.pattern.length > 160) continue
    const code = COLOR_ANSI[r.color]
    if (!code) continue
    try {
      const re = new RegExp(r.pattern, 'g')
      if (re.test('')) continue
      re.lastIndex = 0
      out.push({ re, code })
    } catch {
      // Ignore invalid user regex
    }
  }
  return out
}

function updateSgrState(seq: string, styled: boolean): boolean {
  if (!seq.startsWith('\x1b[') || !seq.endsWith('m')) return styled
  const end = seq.length - 1
  if (end <= 2 || (end === 3 && seq.charCodeAt(2) === 48)) return false
  let next = styled
  let num = 0
  let hasDigit = false
  for (let i = 2; i <= end; i++) {
    const ch = seq.charCodeAt(i)
    if (ch >= 48 && ch <= 57) {
      num = num * 10 + (ch - 48)
      hasDigit = true
    } else if (ch === 59 || i === end) {
      const c = hasDigit ? num : 0
      if (c === 0 || c === 39) next = false
      else if ((c >= 30 && c <= 37) || (c >= 90 && c <= 97) || c === 38) next = true
      num = 0
      hasDigit = false
    }
  }
  return next
}

function applyRulesToPlainText(text: string, rules: CompiledRule[]): string {
  if (text.length < 3 || !rules.length) return text
  interface Match {
    start: number
    end: number
    code: string
  }
  const matches: Match[] = []
  for (const rule of rules) {
    rule.re.lastIndex = 0
    let m: RegExpExecArray | null
    let guard = 0
    while ((m = rule.re.exec(text)) !== null && guard < 120) {
      guard++
      if (!m[0]) {
        rule.re.lastIndex++
        continue
      }
      matches.push({ start: m.index, end: m.index + m[0].length, code: rule.code })
    }
  }
  if (!matches.length) return text
  matches.sort((a, b) => a.start - b.start || b.end - a.end)
  let out = ''
  let cursor = 0
  for (const m of matches) {
    if (m.start < cursor) continue
    if (m.start > cursor) out += text.slice(cursor, m.start)
    out += `${m.code}${text.slice(m.start, m.end)}\x1b[0m`
    cursor = m.end
  }
  if (cursor < text.length) out += text.slice(cursor)
  return out
}

export function createAnsiHighlighter(rules: HighlightRule[]) {
  const compiled = compileHighlightRules(rules)
  let sgrStyled = false
  return {
    reset() {
      sgrStyled = false
    },
    process(chunk: string): string {
      if (!chunk || !compiled.length) return chunk
      if (!chunk.includes('\x1b')) {
        return sgrStyled ? chunk : applyRulesToPlainText(chunk, compiled)
      }
      const parts = chunk.split(ANSI_TOKEN)
      if (parts.length === 1) {
        return sgrStyled ? chunk : applyRulesToPlainText(chunk, compiled)
      }
      let out = ''
      for (let i = 0; i < parts.length; i++) {
        const part = parts[i]
        if (!part) continue
        if (i % 2 === 1) {
          sgrStyled = updateSgrState(part, sgrStyled)
          out += part
        } else {
          out += sgrStyled ? part : applyRulesToPlainText(part, compiled)
        }
      }
      return out
    },
  }
}

export function highlightTerminalOutput(text: string, rules: HighlightRule[] = defaultHighlightRules): string {
  return createAnsiHighlighter(rules).process(text)
}
