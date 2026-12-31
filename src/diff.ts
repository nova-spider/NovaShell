export type DiffKind = 'same' | 'add' | 'del'

export interface DiffRow {
  kind: DiffKind
  leftLine?: number
  rightLine?: number
  text: string
}

export interface DiffResult {
  rows: DiffRow[]
  added: number
  removed: number
  unchanged: number
  truncated: boolean
}

const MAX_LCS_CELLS = 2_500_000

export function computeLineDiff(leftText: string, rightText: string): DiffResult {
  const left = leftText.replace(/\r\n/g, '\n').split('\n')
  const right = rightText.replace(/\r\n/g, '\n').split('\n')

  // Strip common prefix & suffix so even huge config files with localized edits stay instant
  let prefix = 0
  while (prefix < left.length && prefix < right.length && left[prefix] === right[prefix]) {
    prefix++
  }
  let suffix = 0
  while (
    suffix < left.length - prefix &&
    suffix < right.length - prefix &&
    left[left.length - 1 - suffix] === right[right.length - 1 - suffix]
  ) {
    suffix++
  }

  const rows: DiffRow[] = []
  let added = 0
  let removed = 0
  let unchanged = 0

  for (let i = 0; i < prefix; i++) {
    rows.push({ kind: 'same', leftLine: i + 1, rightLine: i + 1, text: left[i] })
    unchanged++
  }

  const midLeft = left.slice(prefix, left.length - suffix)
  const midRight = right.slice(prefix, right.length - suffix)
  const m = midLeft.length
  const n = midRight.length
  let truncated = false

  if (m === 0 && n === 0) {
    // identical
  } else if ((m + 1) * (n + 1) > MAX_LCS_CELLS) {
    // Keep matching lines in large files without allocating a quadratic table.
    truncated = true
    let i = 0
    let j = 0
    while (i < m || j < n) {
      if (i < m && j < n && midLeft[i] === midRight[j]) {
        rows.push({ kind: 'same', leftLine: prefix + i + 1, rightLine: prefix + j + 1, text: midLeft[i] })
        unchanged++
        i++
        j++
        continue
      }
      let del = i < m
      let add = j < n
      if (del && add) {
        for (let k = 1; k <= 32; k++) {
          if (i + k < m && j + k < n && midLeft[i + k] === midRight[j + k]) break
          if (midLeft[i + k] === midRight[j]) { add = false; break }
          if (midLeft[i] === midRight[j + k]) { del = false; break }
        }
      }
      if (del) {
        rows.push({ kind: 'del', leftLine: prefix + i + 1, text: midLeft[i++] })
        removed++
      }
      if (add) {
        rows.push({ kind: 'add', rightLine: prefix + j + 1, text: midRight[j++] })
        added++
      }
    }
  } else {
    const dp = new Int32Array((m + 1) * (n + 1))
    const stride = n + 1
    for (let i = m - 1; i >= 0; i--) {
      for (let j = n - 1; j >= 0; j--) {
        if (midLeft[i] === midRight[j]) {
          dp[i * stride + j] = dp[(i + 1) * stride + (j + 1)] + 1
        } else {
          const down = dp[(i + 1) * stride + j]
          const rightVal = dp[i * stride + (j + 1)]
          dp[i * stride + j] = down >= rightVal ? down : rightVal
        }
      }
    }
    let i = 0
    let j = 0
    while (i < m && j < n) {
      if (midLeft[i] === midRight[j]) {
        rows.push({ kind: 'same', leftLine: prefix + i + 1, rightLine: prefix + j + 1, text: midLeft[i] })
        unchanged++
        i++
        j++
      } else if (dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)]) {
        rows.push({ kind: 'del', leftLine: prefix + i + 1, text: midLeft[i] })
        removed++
        i++
      } else {
        rows.push({ kind: 'add', rightLine: prefix + j + 1, text: midRight[j] })
        added++
        j++
      }
    }
    while (i < m) {
      rows.push({ kind: 'del', leftLine: prefix + i + 1, text: midLeft[i] })
      removed++
      i++
    }
    while (j < n) {
      rows.push({ kind: 'add', rightLine: prefix + j + 1, text: midRight[j] })
      added++
      j++
    }
  }

  for (let i = 0; i < suffix; i++) {
    const li = left.length - suffix + i
    const ri = right.length - suffix + i
    rows.push({ kind: 'same', leftLine: li + 1, rightLine: ri + 1, text: left[li] })
    unchanged++
  }

  return { rows, added, removed, unchanged, truncated }
}

export function formatUnifiedDiff(leftLabel: string, rightLabel: string, diff: DiffResult): string {
  const lines = [`--- ${leftLabel}`, `+++ ${rightLabel}`]
  for (const r of diff.rows) {
    const prefix = r.kind === 'add' ? '+' : r.kind === 'del' ? '-' : ' '
    lines.push(prefix + r.text)
  }
  return lines.join('\n')
}

export interface CompareLine {
  left?: DiffRow
  right?: DiffRow
}

// Pair replacements within each change block. Missing sides stay blank.
export function alignDiff(rows: DiffRow[]) {
  const lines: CompareLine[] = []
  const changes: number[] = []
  let left = 0
  let right = 0
  let inChange = false
  for (const row of rows) {
    if (row.kind === 'same') {
      lines.push({ left: row, right: row })
      left = right = lines.length
      inChange = false
    } else {
      if (!inChange) changes.push(lines.length)
      inChange = true
      const index = row.kind === 'del' ? left++ : right++
      const line = lines[index] ??= {}
      if (row.kind === 'del') line.left = row
      else line.right = row
    }
  }
  return { lines, changes }
}

export function changedSpan(before: string, after: string) {
  let start = 0
  const limit = Math.min(before.length, after.length)
  while (start < limit && before[start] === after[start]) start++
  let end = 0
  while (end < limit - start && before[before.length - end - 1] === after[after.length - end - 1]) end++
  return { start, end }
}
