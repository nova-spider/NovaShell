import type { SyntaxLanguage } from './codeSyntax'

export interface ValidationIssue {
  ok: boolean
  message: string
  line?: number
}

export interface ConflictDiffLine {
  kind: 'same' | 'remote' | 'local'
  remoteLine?: number
  localLine?: number
  text: string
}

/** Validate JSON / YAML / TOML / Nginx / Conf syntax without external dependencies. */
export function validateConfigText(text: string, lang: SyntaxLanguage | 'toml' | 'nginx'): ValidationIssue {
  if (lang === 'json') {
    try {
      JSON.parse(text)
      return { ok: true, message: 'JSON 语法校验通过' }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      const posMatch = /position\s+(\d+)/i.exec(msg)
      let line: number | undefined
      if (posMatch) {
        const pos = Number(posMatch[1])
        line = text.slice(0, pos).split('\n').length
      }
      return { ok: false, message: line ? `第 ${line} 行 JSON 语法错误：${msg}` : `JSON 语法错误：${msg}`, line }
    }
  }

  const lines = text.split('\n')

  if (lang === 'yaml') {
    for (let i = 0; i < lines.length; i++) {
      const raw = lines[i].replace(/\r$/, '')
      if (!raw.trim() || raw.trim().startsWith('#')) continue
      if (/^\s*\t/.test(raw)) {
        return { ok: false, line: i + 1, message: `第 ${i + 1} 行：YAML 缩进不允许使用 Tab 字符` }
      }
      const stripped = raw.replace(/\\["']/g, '')
      const sq = (stripped.match(/'/g) ?? []).length
      const dq = (stripped.match(/"/g) ?? []).length
      if (dq % 2 !== 0 && !raw.trim().startsWith('#') && !raw.includes("'")) {
        return { ok: false, line: i + 1, message: `第 ${i + 1} 行：双引号未闭合` }
      }
      if (sq % 2 !== 0 && !raw.trim().startsWith('#') && !raw.includes('"')) {
        return { ok: false, line: i + 1, message: `第 ${i + 1} 行：单引号未闭合` }
      }
    }
    return { ok: true, message: 'YAML 基础语法校验通过' }
  }

  const effective =
    lang === 'conf'
      ? lines.some((l) => l.includes('{') || l.includes('}'))
        ? 'nginx'
        : 'toml'
      : lang

  if (effective === 'toml') {
    for (let i = 0; i < lines.length; i++) {
      const trimmed = lines[i].trim()
      if (!trimmed || trimmed.startsWith('#') || trimmed.startsWith(';')) continue
      if (trimmed.startsWith('[')) {
        if (!trimmed.endsWith(']') && !trimmed.includes('] #')) {
          return { ok: false, line: i + 1, message: `第 ${i + 1} 行：配置段头缺少闭合 ]` }
        }
        continue
      }
      if (!trimmed.includes('=')) {
        return { ok: false, line: i + 1, message: `第 ${i + 1} 行：缺少键值对赋值符 =` }
      }
    }
    return { ok: true, message: 'TOML / INI 基础语法校验通过' }
  }

  if (effective === 'nginx') {
    let depth = 0
    for (let i = 0; i < lines.length; i++) {
      const clean = lines[i].split('#')[0].trim()
      if (!clean) continue
      for (const ch of clean) {
        if (ch === '{') depth++
        else if (ch === '}') {
          depth--
          if (depth < 0) {
            return { ok: false, line: i + 1, message: `第 ${i + 1} 行：出现多余的闭合花括号 }` }
          }
        }
      }
      if (!clean.endsWith('{') && !clean.endsWith('}') && !clean.endsWith(';') && !clean.endsWith('\\')) {
        return { ok: false, line: i + 1, message: `第 ${i + 1} 行：Nginx 指令可能缺少结尾分号 ;` }
      }
    }
    if (depth !== 0) {
      return { ok: false, message: `Nginx 配置存在 ${depth} 个未闭合的花括号 {` }
    }
    return { ok: true, message: 'Nginx 配置块与分号校验通过' }
  }

  return { ok: true, message: '当前语言无内置语法校验' }
}

/** Format JSON with 2-space indentation; returns formatted string or throws SyntaxError. */
export function formatJsonText(text: string): string {
  return JSON.stringify(JSON.parse(text), null, 2) + (text.endsWith('\n') ? '\n' : '')
}

/** Build a compact conflict diff showing lines that differ between latest remote and local draft. */
export function buildConflictDiff(remoteText: string, localText: string, maxLines = 160): ConflictDiffLine[] {
  const r = remoteText.replace(/\r\n/g, '\n').split('\n')
  const l = localText.replace(/\r\n/g, '\n').split('\n')
  const out: ConflictDiffLine[] = []
  let i = 0
  let j = 0
  while ((i < r.length || j < l.length) && out.length < maxLines) {
    if (i < r.length && j < l.length && r[i] === l[j]) {
      i++
      j++
      continue
    }
    // Look ahead up to 4 lines for simple insertions/deletions
    let matched = false
    for (let look = 1; look <= 4; look++) {
      if (i + look < r.length && j < l.length && r[i + look] === l[j]) {
        for (let k = 0; k < look && out.length < maxLines; k++) {
          out.push({ kind: 'remote', remoteLine: i + 1, text: r[i] })
          i++
        }
        matched = true
        break
      }
      if (j + look < l.length && i < r.length && r[i] === l[j + look]) {
        for (let k = 0; k < look && out.length < maxLines; k++) {
          out.push({ kind: 'local', localLine: j + 1, text: l[j] })
          j++
        }
        matched = true
        break
      }
    }
    if (!matched) {
      if (i < r.length && out.length < maxLines) {
        out.push({ kind: 'remote', remoteLine: i + 1, text: r[i] })
        i++
      }
      if (j < l.length && out.length < maxLines) {
        out.push({ kind: 'local', localLine: j + 1, text: l[j] })
        j++
      }
    }
  }
  return out
}
