import { shallowRef } from 'vue'

export interface TransferRecord {
  id: string
  direction: 'upload' | 'download'
  hostKey: string
  name: string
  remotePath: string
  localPath?: string
  size: number
  files: number
  status: 'done' | 'failed' | 'cancelled'
  error?: string
  finishedAt: number
  durationMs: number
}

const STORAGE_KEY = 'novashell:transfer-history'
const MAX_RECORDS = 100

function loadHistory(): TransferRecord[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return []
    const parsed: unknown = JSON.parse(raw)
    if (!Array.isArray(parsed)) return []
    return parsed
      .filter((item): item is TransferRecord => {
        if (!item || typeof item !== 'object') return false
        const r = item as Record<string, unknown>
        return (
          typeof r.id === 'string' &&
          (r.direction === 'upload' || r.direction === 'download') &&
          typeof r.name === 'string' &&
          typeof r.remotePath === 'string' &&
          typeof r.finishedAt === 'number'
        )
      })
      .slice(0, MAX_RECORDS)
  } catch {
    return []
  }
}

function saveHistory(list: TransferRecord[]) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(list.slice(0, MAX_RECORDS)))
  } catch {
    // ignore quota or storage errors
  }
}

const transferHistory = shallowRef<TransferRecord[]>(loadHistory())

export function addTransferRecord(record: Omit<TransferRecord, 'id' | 'finishedAt'>): TransferRecord {
  const entry: TransferRecord = {
    ...record,
    id: typeof crypto !== 'undefined' && 'randomUUID' in crypto ? crypto.randomUUID() : String(Date.now()) + Math.random(),
    finishedAt: Date.now(),
  }
  const next = [entry, ...transferHistory.value].slice(0, MAX_RECORDS)
  transferHistory.value = next
  saveHistory(next)
  return entry
}

export function removeTransferRecord(id: string) {
  const next = transferHistory.value.filter((r) => r.id !== id)
  transferHistory.value = next
  saveHistory(next)
}

export function clearTransferHistory(direction?: 'upload' | 'download', hostKey?: string) {
  const next = transferHistory.value.filter((r) => {
    if (direction && r.direction !== direction) return true
    if (hostKey && r.hostKey !== hostKey) return true
    return false
  })
  transferHistory.value = next
  saveHistory(next)
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return ''
  if (ms < 1000) return `${Math.max(1, Math.round(ms))}ms`
  const sec = ms / 1000
  if (sec < 60) return `${sec.toFixed(1)}s`
  const m = Math.floor(sec / 60)
  const s = Math.round(sec % 60)
  return `${m}m ${s}s`
}

export function formatEta(remainingBytes: number, speedBps: number): string {
  if (remainingBytes <= 0 || speedBps <= 1) return ''
  const secs = Math.ceil(remainingBytes / speedBps)
  if (secs < 60) return `剩余约 ${secs}s`
  const m = Math.floor(secs / 60)
  const s = secs % 60
  return `剩余约 ${m}m ${s}s`
}

export function formatShortTimestamp(ts: number): string {
  const d = new Date(ts)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const mi = String(d.getMinutes()).padStart(2, '0')
  return `${mm}-${dd} ${hh}:${mi}`
}

export function useTransferHistory() {
  return {
    transferHistory,
    addTransferRecord,
    removeTransferRecord,
    clearTransferHistory,
  }
}
