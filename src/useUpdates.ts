import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { computed, reactive } from 'vue'
import { version } from '../package.json'

export const repo = 'https://github.com/nova-spider/NovaShell'
export const displayVersion = version.replace(/\.0-beta(?=\.|$)/, ' Beta')
export const day = 86_400_000
export function due(last: number, now: number) {
  return !last || now < last || now - last >= day
}

type Update = { version: string; notes: string; size?: number }
type Phase = 'idle' | 'checking' | 'current' | 'available' | 'downloading' | 'ready' | 'installing'
function read(key: string) {
  try { return localStorage.getItem('updates.' + key) } catch { return null }
}
function write(key: string, value: string) {
  try { localStorage.setItem('updates.' + key, value) } catch { /* session only */ }
}
const beta = read('beta') === null ? version.includes('-beta') : read('beta') === 'true'
export const updates = reactive({
  auto: read('auto') !== 'false', beta, last: Number(read('last.' + beta)) || 0,
  phase: 'idle' as Phase, info: undefined as Update | undefined,
  error: '', received: 0, total: 0, prompt: false,
})
export const busy = computed(() => ['checking','downloading','installing'].includes(updates.phase))
export function toggleAuto() {
  updates.auto = !updates.auto
  write('auto', String(updates.auto))
}
export function changeChannel() {
  if (busy.value || updates.phase === 'ready') return
  updates.beta = !updates.beta
  write('beta', String(updates.beta))
  updates.last = Number(read('last.' + updates.beta)) || 0
  updates.info = undefined
  updates.error = ''
  updates.phase = 'idle'
  updates.prompt = false
}
export function skip() {
  if (updates.info) write('skip.' + updates.beta, updates.info.version)
  updates.prompt = false
  updates.phase = 'idle'
  updates.info = undefined
}
export async function checkUpdate(automatic = false) {
  if (busy.value || updates.phase === 'ready') return
  if (automatic && (!updates.auto || !due(Number(read('attempt.' + updates.beta)), Date.now()))) return
  write('attempt.' + updates.beta, String(Date.now()))
  updates.phase = 'checking'
  updates.error = ''
  updates.info = undefined
  updates.prompt = false
  try {
    const info = await invoke<Update | null>('check_update', { beta: updates.beta })
    updates.last = Date.now()
    write('last.' + updates.beta, String(updates.last))
    updates.info = info ?? undefined
    updates.phase = info ? 'available' : 'current'
    updates.prompt = !!info && automatic && updates.auto && info.version !== read('skip.' + updates.beta)
  } catch (e) {
    updates.phase = 'idle'
    // A failed background check should not interrupt a session. Manual checks explain the failure.
    if (!automatic) updates.error = String(e)
  }
}
export async function download() {
  if (!updates.info || updates.phase !== 'available') return
  updates.phase = 'downloading'
  updates.error = ''
  updates.received = 0
  updates.total = updates.info.size || 0
  const progress = new Channel<[number,number|null]>()
  progress.onmessage = ([n,total]) => {
    updates.received = n
    if (total) updates.total = total
  }
  try {
    await invoke('download_update', { version: updates.info.version, progress })
    updates.phase = 'ready'
  } catch (e) {
    updates.error = String(e)
    updates.phase = 'available'
  }
}
export async function install() {
  if (!updates.info || updates.phase !== 'ready') return
  updates.phase = 'installing'
  try {
    await invoke('install_update', { version: updates.info.version })
  } catch (e) {
    updates.error = String(e)
    updates.phase = 'idle'
    updates.info = undefined
  }
}
export function scheduleChecks() {
  if (!isTauri() || import.meta.env.DEV) return () => {}
  const run = () => { if (!document.hidden) void checkUpdate(true) }
  const first = setTimeout(run, 15_000)
  const timer = setInterval(run, 60 * 60 * 1000)
  return () => { clearTimeout(first); clearInterval(timer) }
}
