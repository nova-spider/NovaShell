export type SyntaxLanguage =
  | 'plain'
  | 'json'
  | 'yaml'
  | 'shell'
  | 'conf'
  | 'js'
  | 'python'
  | 'rust'
  | 'go'
  | 'sql'
  | 'html'
  | 'css'

export const syntaxLanguages: { id: SyntaxLanguage; label: string }[] = [
  { id: 'plain', label: '纯文本' },
  { id: 'json', label: 'JSON' },
  { id: 'yaml', label: 'YAML' },
  { id: 'shell', label: 'Shell / Bash' },
  { id: 'conf', label: 'Conf / Nginx / INI' },
  { id: 'js', label: 'JS / TS / Vue' },
  { id: 'python', label: 'Python' },
  { id: 'rust', label: 'Rust' },
  { id: 'go', label: 'Go' },
  { id: 'sql', label: 'SQL' },
  { id: 'html', label: 'HTML / XML' },
  { id: 'css', label: 'CSS' },
]

export function detectLanguage(filename: string): SyntaxLanguage {
  const lower = filename.toLowerCase()
  if (lower === 'dockerfile' || lower.endsWith('.dockerfile') || lower === 'makefile') return 'shell'
  if (lower.startsWith('.env') || lower.endsWith('.env')) return 'conf'
  const ext = lower.includes('.') ? lower.slice(lower.lastIndexOf('.') + 1) : ''
  switch (ext) {
    case 'json':
    case 'jsonc':
      return 'json'
    case 'yml':
    case 'yaml':
      return 'yaml'
    case 'sh':
    case 'bash':
    case 'zsh':
    case 'fish':
    case 'service':
      return 'shell'
    case 'conf':
    case 'cfg':
    case 'ini':
    case 'toml':
    case 'properties':
    case 'cnf':
      return 'conf'
    case 'js':
    case 'mjs':
    case 'cjs':
    case 'ts':
    case 'mts':
    case 'jsx':
    case 'tsx':
    case 'vue':
      return 'js'
    case 'py':
      return 'python'
    case 'rs':
      return 'rust'
    case 'go':
      return 'go'
    case 'sql':
      return 'sql'
    case 'html':
    case 'htm':
    case 'xml':
    case 'svg':
      return 'html'
    case 'css':
    case 'scss':
    case 'less':
      return 'css'
    default:
      return 'plain'
  }
}

export type TokenKind = '' | 'comment' | 'string' | 'keyword' | 'number' | 'key' | 'tag'
export interface SyntaxToken {
  text: string
  kind: TokenKind
}

const KEYWORDS: Record<SyntaxLanguage, string> = {
  plain: '',
  json: 'true|false|null',
  yaml: 'true|false|null|yes|no|on|off',
  shell:
    'if|then|else|elif|fi|for|in|do|done|while|until|case|esac|function|export|local|readonly|return|exit|echo|printf|set|unset|source|sudo|systemctl|docker|nginx|grep|awk|sed',
  conf: 'server|location|upstream|http|events|include|listen|server_name|root|index|proxy_pass|proxy_set_header|return|if|set|ssl_certificate|ssl_certificate_key|true|false|on|off',
  js: 'import|export|from|default|const|let|var|function|return|async|await|if|else|for|while|switch|case|break|continue|try|catch|finally|throw|new|class|extends|interface|type|enum|true|false|null|undefined|void|typeof',
  python:
    'def|class|return|import|from|as|if|elif|else|for|in|while|try|except|finally|raise|with|yield|lambda|pass|break|continue|and|or|not|is|None|True|False|async|await',
  rust: 'fn|let|mut|const|static|pub|crate|mod|use|struct|enum|impl|trait|for|in|while|loop|if|else|match|return|break|continue|async|await|move|ref|where|type|unsafe|true|false|Some|None|Ok|Err|Self',
  go: 'package|import|func|return|var|const|type|struct|interface|map|chan|go|defer|select|case|default|if|else|for|range|switch|break|continue|true|false|nil',
  sql: 'SELECT|FROM|WHERE|JOIN|LEFT|RIGHT|INNER|OUTER|ON|GROUP|BY|ORDER|LIMIT|OFFSET|INSERT|INTO|VALUES|UPDATE|SET|DELETE|CREATE|TABLE|INDEX|ALTER|DROP|AS|AND|OR|NOT|NULL|IN|IS|DISTINCT|HAVING|UNION|ALL|CASE|WHEN|THEN|ELSE|END',
  html: '',
  css: 'important|inherit|initial|none|auto|flex|grid|block|inline|relative|absolute|fixed|sticky|solid|transparent',
}

function commentPattern(lang: SyntaxLanguage): string {
  switch (lang) {
    case 'js':
    case 'rust':
    case 'go':
    case 'css':
      return '\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/'
    case 'sql':
      return '--[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/'
    case 'html':
      return '<!--[\\s\\S]*?-->'
    case 'json':
      return '\\/\\/[^\\n]*'
    default:
      return '#[^\\n]*|;[^\\n]*'
  }
}

const regexCache = new Map<SyntaxLanguage, RegExp>()

function languageRegex(lang: SyntaxLanguage): RegExp | null {
  if (lang === 'plain') return null
  let cached = regexCache.get(lang)
  if (cached) return cached
  const cmt = commentPattern(lang)
  const kw = KEYWORDS[lang]
  const parts: string[] = [
    `(${cmt})`,
    `("(?:\\\\.|[^"\\\\])*"|'(?:\\\\.|[^'\\\\])*'|\`(?:\\\\.|[^\`\\\\])*\`)`,
  ]
  if (lang === 'html') {
    parts.push(`(<\\/?[\\w:-]+|\\/?\\s*>)`)
  } else {
    parts.push(`(\\b[\\w.-]{1,64}(?=\\s*[:=]))`)
  }
  if (kw) {
    parts.push(`(\\b(?:${kw})\\b)`)
  }
  parts.push(`(\\b0x[0-9a-fA-F]+\\b|\\b\\d+(?:\\.\\d+)?\\b)`)
  const flags = lang === 'sql' ? 'gi' : 'g'
  cached = new RegExp(parts.join('|'), flags)
  regexCache.set(lang, cached)
  return cached
}

export function tokenizeLine(line: string, lang: SyntaxLanguage): SyntaxToken[] {
  if (!line || lang === 'plain') return [{ text: line, kind: '' }]
  const re = languageRegex(lang)
  if (!re) return [{ text: line, kind: '' }]
  re.lastIndex = 0
  const out: SyntaxToken[] = []
  let last = 0
  let m: RegExpExecArray | null
  let guard = 0
  while ((m = re.exec(line)) !== null && guard < 400) {
    guard++
    if (m.index > last) out.push({ text: line.slice(last, m.index), kind: '' })
    const text = m[0]
    let kind: TokenKind = ''
    if (m[1]) kind = 'comment'
    else if (m[2]) kind = 'string'
    else if (m[3]) kind = lang === 'html' ? 'tag' : 'key'
    else if (KEYWORDS[lang] && m[4]) kind = 'keyword'
    else kind = 'number'
    out.push({ text, kind })
    last = m.index + text.length
    if (!text.length) re.lastIndex++
  }
  if (last < line.length) out.push({ text: line.slice(last), kind: '' })
  return out.length ? out : [{ text: line, kind: '' }]
}

/**
 * Compute foldable line ranges (0-based inclusive start -> inclusive end).
 * Supports brace/bracket blocks ({...}, [...]) and indentation blocks (YAML / Python / Conf).
 */
export function computeFoldRegions(lines: string[], lang: SyntaxLanguage): Map<number, number> {
  const regions = new Map<number, number>()
  if (lines.length < 2) return regions

  if (lang === 'yaml' || lang === 'python') {
    const indents = lines.map((line) => {
      if (!line.trim() || line.trimStart().startsWith('#')) return -1
      return line.length - line.trimStart().length
    })
    for (let i = 0; i < lines.length - 1; i++) {
      const base = indents[i]
      if (base < 0) continue
      const trimmed = lines[i].trimEnd()
      if (!trimmed.endsWith(':') && !trimmed.endsWith('|-') && !trimmed.endsWith('>-')) continue
      let end = i
      for (let j = i + 1; j < lines.length; j++) {
        if (indents[j] === -1) continue
        if (indents[j] > base) end = j
        else break
      }
      if (end > i) regions.set(i, end)
    }
    return regions
  }

  const stack: { ch: '{' | '['; line: number }[] = []
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    let inQuote: string | null = null
    for (let c = 0; c < line.length; c++) {
      const ch = line[c]
      if (inQuote) {
        if (ch === '\\') {
          c++
          continue
        }
        if (ch === inQuote) inQuote = null
        continue
      }
      if (ch === '"' || ch === "'" || ch === '`') {
        inQuote = ch
        continue
      }
      if (ch === '#' && (lang === 'shell' || lang === 'conf')) break
      if (ch === '/' && line[c + 1] === '/') break
      if (ch === '{' || ch === '[') {
        stack.push({ ch, line: i })
      } else if (ch === '}' || ch === ']') {
        const expected = ch === '}' ? '{' : '['
        for (let s = stack.length - 1; s >= 0; s--) {
          if (stack[s].ch === expected) {
            const start = stack[s].line
            stack.splice(s, 1)
            if (i > start + 1 && !regions.has(start)) {
              regions.set(start, i)
            }
            break
          }
        }
      }
    }
  }
  return regions
}
