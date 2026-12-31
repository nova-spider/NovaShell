// Require the Spring Boot header before hiding metadata. Keep continuation
// lines (SQL, stack frames, JSON) untouched, even when they contain colons.
const spring = /^\d{4}-\d\d-\d\d[T ](\d\d:\d\d:\d\d(?:[.,]\d+)?)(?:Z|[+-]\d\d:?\d\d)?\s+(TRACE|DEBUG|INFO|WARN|ERROR|FATAL)\s+\d+\s+---\s+(?:\[[^\]\r\n]*\]\s*)+[\w.$/-]+\s*:\s?(.*)$/u

export function focusLog(line: string) {
  const match = spring.exec(line)
  return match ? match[1] + ' ' + match[2] + '  ' + match[3] : line
}

// Inspect a foreground command without evaluating shell text. A completed
// snapshot must remain readable after a fast command returns to its prompt.
export function logCommand(raw: string): 'snapshot' | 'follow' | undefined {
  const command = raw.trim().replace(/'[^']*'|"(?:\\.|[^"\\])*"|\\./g, 'file')
  if (/['"`;&<>\r\n]|\$\(|\|\|/.test(command)) return
  const [head, ...pipes] = command.split('|')
  if (pipes.some(part => !/^\s*(?:grep|egrep|fgrep|rg|sed|awk)\s+\S/.test(part))) return
  const args = head.trim().split(/\s+/)
  if (args[0] === 'sudo') {
    args.splice(0, args[1] === '-u' ? 3 : 1)
  }
  if (args.some(arg => /^--(?:help|version)$/.test(arg))) return
  const tool = args.shift()?.replace(/^\/(?:usr\/)?bin\//, '')

  if (!tool) return
  if (tool === 'tail') {
    let follow = false
    let file = false
    let options = true
    for (const arg of args) {
      if (options && arg === '--') options = false
      else if (options && /^-(?:[qv]*[fF][qv]*|[qv]*[fF][qv]*[nc]\d*|\d+[fF]|-follow(?:=name|=descriptor)?)$/.test(arg)) follow = true
      else if (!arg.startsWith('-') || !options) file = true
    }
    return follow && file ? 'follow' : undefined
  }
  // Consume only known global options; "docker exec ... logs" isn't a log command.
  function skipOptions() {
    while (args[0]?.startsWith('-')) {
      const flag = args.shift()!
      if (/^(?:--(?:context|host|namespace|kubeconfig|cluster|project-name|project-directory|env-file|profile|file)|-[nHpf])$/.test(flag)) args.shift()
    }
  }
  if (tool !== 'journalctl') {
    if (!['docker', 'docker-compose', 'podman', 'kubectl', 'oc', 'pm2'].includes(tool)) return
    skipOptions()
    if ((tool === 'docker' || tool === 'podman') && /^(compose|service|container)$/.test(args[0])) {
      args.shift()
      skipOptions()
    }
    if (args.shift() !== 'logs') return
  } else if (args.some(arg => /^--(?:vacuum-|rotate|flush|sync|verify|disk-usage|list-|setup-keys)/.test(arg))) return
  const stream = args.some(arg => /^(?:--follow(?:=true)?|-[a-zA-Z]*f[a-zA-Z]*)$/.test(arg))
  return stream || (tool === 'pm2' && !args.includes('--nostream')) ? 'follow' : 'snapshot'
}

export function changesDirectoryContents(raw: string) {
  const text = raw.replace(/'[^']*'|"(?:\\.|[^"\\])*"|\\./g, 'file')
  return /(?:^|[;&|\n])\s*(?:sudo\s+(?:-u\s+\S+\s+)?|command\s+)?(?:\/(?:usr\/)?bin\/)?(?:rm|rmdir|mv|cp|mkdir|touch|ln|unlink|install|unzip|tar|rsync|truncate)(?:\s|$)/.test(text)
}

export const logLevels = ['FATAL', 'ERROR', 'WARN', 'INFO', 'DEBUG', 'TRACE'] as const
type LogLevel = typeof logLevels[number]

// Prefer an explicit structured field over words inside a JSON message.
export function logSeverity(line: string) {
  const match = /"(?:level|severity|levelname|log\.level)"\s*:\s*"(FATAL|ERROR|WARN(?:ING)?|INFO|DEBUG|TRACE)"/i.exec(line)
    ?? /\b(FATAL|ERROR|WARN(?:ING)?|INFO|DEBUG|TRACE)\b/i.exec(line)
  if (!match) return
  const word = match[1]
  const start = match.index + match[0].lastIndexOf(word)
  const level = word.toUpperCase()
  return { start, end: start + word.length, level: (level === 'WARNING' ? 'WARN' : level) as LogLevel }
}

type LogPart = { text: string; level?: LogLevel; hit?: number }
type Keyword = { text: string; color: number }
const paletteSize = 8

export function keywordPattern(query: string, previous: Keyword[] = []) {
  const unique = new Map<string, string>()
  for (const raw of query.split(/(?<!\\)[,，]/)) {
    const text = raw.trim().replace(/\\([,，])/g, '$1')
    if (text && !unique.has(text.toLowerCase())) unique.set(text.toLowerCase(), text)
  }
  const keys = [...unique.keys()].slice(0, paletteSize)
  const colors = new Map(previous.map(term => [term.text.toLowerCase(), term.color]))
  const reserved = new Set(keys.map(key => colors.get(key)))
  const free = Array.from({ length: paletteSize }, (_, i) => i + 1).filter(color => !reserved.has(color))
  const terms = keys.map(key => ({ text: unique.get(key)!, color: colors.get(key) ?? free.shift()! }))
  // Prefer the longest match at each position, keeping colors in input order.
  const ordered = terms.slice().sort((a, b) => b.text.length - a.text.length)
  const source = ordered.map(({ text }) => '(' + text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ')').join('|')
  const regex = source ? new RegExp(source, 'giu') : undefined
  const matches = (line: string) => {
    if (!regex) return true
    regex.lastIndex = 0
    return regex.test(line)
  }
  return { terms, ordered, regex, matches, limited: unique.size > paletteSize }
}

// Create text nodes only. Neither the query nor the remote log is HTML.
export function logParts(line: string, pattern: ReturnType<typeof keywordPattern>, budget: { remaining: number }) {
  const severity = logSeverity(line)
  const parts: LogPart[] = []
  const add = (start: number, end: number, hit?: number) => {
    if (start >= end) return
    if (!severity || end <= severity.start || start >= severity.end) {
      parts.push({ text: line.slice(start, end), hit })
      return
    }
    if (start < severity.start) parts.push({ text: line.slice(start, severity.start), hit })
    parts.push({ text: line.slice(Math.max(start, severity.start), Math.min(end, severity.end)), level: severity.level, hit })
    if (end > severity.end) parts.push({ text: line.slice(severity.end, end), hit })
  }
  let pos = 0
  const { regex, ordered } = pattern
  if (regex && budget.remaining) {
    regex.lastIndex = 0
    let match
    while (budget.remaining && (match = regex.exec(line))) {
      add(pos, match.index)
      pos = match.index + match[0].length
      const index = match.findIndex((value, i) => i > 0 && value !== undefined) - 1
      add(match.index, pos, ordered[index].color)
      budget.remaining--
    }
  }
  add(pos, line.length)
  return parts
}
