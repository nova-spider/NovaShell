<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, shallowRef, useTemplateRef, watch, nextTick } from 'vue'
import { logCommand, changesDirectoryContents } from './logs'
import LogViewer from './LogViewer.vue'
import Modal from './Modal.vue'
import { Terminal, type IMarker } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { FitAddon } from '@xterm/addon-fit'
import { SearchAddon } from '@xterm/addon-search'
import { invoke } from '@tauri-apps/api/core'
import {
  Activity,
  ArrowDown,
  ArrowUp,
  Bookmark,
  Cable,
  Clipboard,
  ClipboardCheck,
  ClipboardType,
  CodeXml,
  Columns2,
  Copy,
  CopyPlus,
  Download,
  Eraser,
  FolderOpen,
  Layers,
  Loader2,
  RotateCw,
  Rows2,
  Search,
  Sparkles,
  TextSelect,
  Upload,
  X,
} from 'lucide-vue-next'
import ContextMenu, { type MenuItem } from './ContextMenu.vue'
import { openSession } from './api/ssh'
import { createAnsiHighlighter } from './highlight'
import { detectDangerousCommand, interactivePrompt, privateCommand, requiresManualLogin } from './safety'
import { askConfirm } from './useConfirm'
import {
  endpoint,
  hostColor,
  hostColorLabel,
  extractPromptPath,
  longPrompt,
  formatPlainPaste,
  label,
  reportedPath,
  vaulted,
  type Snippet,
  type Tab,
  type Preferences,
} from './model'

const URL_RE = /https?:\/\/[^\s"'<>)\]]+/g
const REMOTE_PATH_RE = /(?:^|[\s:'"(=])(\/(?:etc|var|opt|home|root|mnt|srv|usr|tmp|app|data|www)\/[^\s"'<>:,;)\]]+)/g

const commonCommands = [
  'systemctl status ',
  'vim ',
  'apt -s install ',
  'sudo apt install ',
  'sudo apt update',
  'sudo yum install ',
  'sudo dnf install ',
  'apt show ',
  'yum info ',
  'dnf info ',
  'systemctl restart ',
  'journalctl -xeu ',
  'ss -tulpn',
  'tail -n 100 -f ',
  'grep -rn ',
  'find . -name ',
  'tar -czvf ',
  'tar -xzvf ',
  'df -h',
  'du -sh *',
  'free -h',
  'ls -lah',
  'nginx -t && nginx -s reload',
  'tmux ls',
  'tmux attach -t ',
]

const props = defineProps<{
  tab: Tab
  active: boolean
  split: boolean
  settings: Preferences
  broadcastHosts?: string[]
  broadcasting?: boolean
  commandHistory?: string[]
  snippets?: Snippet[]
}>()
const emit = defineEmits<{
  retry: []
  activate: []
  unsplit: []
  status: [id: string, state: Tab['state']]
  notify: [text: string]
  directory: [path: string]
  command: [line: string]
  filesChanged: [id: string]
  broadcast: [data: string]
  dock: [mode: 'files' | 'metrics' | 'tunnels']
  upload: []
  splitPane: [vertical: boolean]
  duplicate: []
  reattachTmux: [session: string]
  openRemotePath: [path: string]
  longDone: [message: string]
  saveSnippet: [command: string]
  needMfa: [prompt: string]
  cmdTiming: [info: { command: string; durationMs: number }]
}>()
const viewport = useTemplateRef<HTMLDivElement>('viewport')
const searchInput = useTemplateRef<HTMLInputElement>('searchInput')
const ctxMenu = useTemplateRef<InstanceType<typeof ContextMenu>>('ctxMenu')
const notice = shallowRef(''),
  remoteScreen = shallowRef(false),
  finding = shallowRef(false),
  query = shallowRef(''),
  missing = shallowRef(false),
  typedLine = shallowRef(''),
  reconnectCountdown = shallowRef(0),
  reconnectAttempt = shallowRef(0),
  waitingForNetwork = shallowRef(false),
  selBubble = shallowRef<{ x: number; y: number; text: string }>()

const envColor = computed(() => hostColor(props.tab))
let reconnectTimer = 0
let reconnectTick = 0
let manualStop = false
let promptFrame = 0
let lastSentCols = 0
let lastSentRows = 0
let pendingWriteText = ''
let pendingWriteAcks: (() => void)[] = []
let pendingEndReason = ''
let termWriting = false
let probeInFlight = false
let pendingLabel = ''
let lastCmdMark: IMarker | undefined
let running: { marker: IMarker; start: number; name: string } | undefined
const logsOpen = shallowRef(false)
const blocksOpen = shallowRef(false)
const blocks = shallowRef<{ name: string; durationMs: number; code: string; output: string }[]>([])

function shellBoundary(value: string) {
  const [event, status] = value.split(';')
  if (term.buffer.active !== term.buffer.normal) return false
  if (event === 'C' && !running) {
    const marker = term.registerMarker()
    if (marker) running = { marker, start: performance.now(), name: pendingLabel || '远程命令' }
    pendingLabel = ''
  } else if (event === 'D' || event === 'A') {
    finishFileChange()
    if (!snapshotReader.value) cancelTailReader()
    pendingLabel = ''
    if (!running) return false
    const { marker, start, name } = running
    running = undefined
    const durationMs = Math.max(1, Math.round(performance.now() - start))
    const buf = term.buffer.normal
    const end = buf.baseY + buf.cursorY
    const lines = []
    if (marker.line >= 0) {
      for (let i = Math.max(marker.line, end - 79); i <= end; i++)
        lines.push(buf.getLine(i)?.translateToString(true) ?? '')
    }
    marker.dispose()
    const code = event === 'D' && /^\d{1,5}$/.test(status) ? status : '未知'
    const output = lines.join('\n').trimEnd().slice(-16384)
    blocks.value = [{ name, durationMs, code, output }, ...blocks.value.slice(0, 29)]
    emit('cmdTiming', { command: name, durationMs })
    if (props.settings.longCmdNotifySec > 0 && durationMs >= props.settings.longCmdNotifySec * 1000 &&
        (!props.active || !document.hasFocus()))
      emit('longDone', label(props.tab) + '：' + name + ' 已结束，退出码 ' + code)
  }
  return false
}
interface LineBookmark {
  id: string
  line: number
  preview: string
  time: string
}
const lineBookmarks = shallowRef<LineBookmark[]>([])
const bookmarksOpen = shallowRef(false)

function recordCmdMark(command: string, observed = command) {
  if (props.tab.native && changesDirectoryContents(observed)) {
    filesPending = true
    scheduleFileRefresh()
  }
  scheduleTailReader(observed)
  lastCmdMark?.dispose()
  lastCmdMark = term.registerMarker()
  pendingLabel = privateCommand(command) ? '敏感命令' : command.slice(0,48)
}

async function copyLastOutput() {
  const buf = term.buffer.normal
  const endLine = buf.baseY + buf.cursorY
  const startLine = lastCmdMark && lastCmdMark.line >= 0 ? lastCmdMark.line : Math.max(0, endLine - 30)
  const lines: string[] = []
  for (let i = startLine; i <= endLine && i < buf.length; i++) {
    const line = buf.getLine(i)
    if (!line) continue
    const text = line.translateToString(true)
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text
    else lines.push(text)
  }
  while (lines.length && !lines[lines.length - 1].trim()) lines.pop()
  if (!lines.length) {
    emit('notify', '当前没有可复制的命令输出')
    return
  }
  try {
    await navigator.clipboard.writeText(lines.join('\r\n'))
    emit('notify', `已复制上次命令及输出（${lines.length} 行）`)
  } catch {
    emit('notify', '无法访问剪贴板')
  }
}

function addBookmark() {
  if (appOwnsScreen()) {
    emit('notify', '请退出全屏程序后再添加终端书签')
    focus()
    return
  }
  const buf = term.buffer.normal
  const lineIdx = buf.baseY + buf.cursorY
  const raw = buf.getLine(lineIdx)?.translateToString(true).trim() || `第 ${lineIdx + 1} 行`
  const now = new Date()
  const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}:${String(now.getSeconds()).padStart(2, '0')}`
  const bm: LineBookmark = {
    id: `${lineIdx}-${Date.now()}`,
    line: lineIdx,
    preview: raw.slice(0, 60),
    time,
  }
  lineBookmarks.value = [bm, ...lineBookmarks.value.filter((b) => b.line !== lineIdx)].slice(0, 20)
  emit('notify', `已标记书签：第 ${lineIdx + 1} 行`)
}

function jumpBookmark(line: number) {
  term.scrollToLine(Math.max(0, line - 2))
  bookmarksOpen.value = false
  term.focus()
}

function removeBookmark(id: string) {
  lineBookmarks.value = lineBookmarks.value.filter((b) => b.id !== id)
  if (!lineBookmarks.value.length) bookmarksOpen.value = false
}

function clearReconnect() {
  window.clearTimeout(reconnectTimer)
  window.clearInterval(reconnectTick)
  reconnectCountdown.value = 0
  waitingForNetwork.value = false
}

function scheduleAutoReconnect() {
  clearReconnect()
  if (
    disposed ||
    manualStop ||
    !props.settings.autoReconnect ||
    !props.tab.native ||
    !vaulted(props.tab) ||
    reconnectAttempt.value >= 5
  )
    return
  if (typeof navigator !== 'undefined' && navigator.onLine === false) {
    waitingForNetwork.value = true
    return
  }
  const delays = [2, 4, 8, 16, 30]
  const sec = delays[reconnectAttempt.value] ?? 30
  reconnectAttempt.value += 1
  reconnectCountdown.value = sec
  reconnectTick = window.setInterval(() => {
    if (reconnectCountdown.value > 1) reconnectCountdown.value -= 1
    else window.clearInterval(reconnectTick)
  }, 1000)
  reconnectTimer = window.setTimeout(() => {
    clearReconnect()
    if (!disposed && !manualStop && props.settings.autoReconnect && notice.value) {
      if (props.tab.tmuxSession) emit('reattachTmux', props.tab.tmuxSession)
      else emit('retry')
    }
  }, sec * 1000)
}

function triggerReconnect(delayMs = 0) {
  if (
    disposed ||
    manualStop ||
    !notice.value ||
    !props.settings.autoReconnect ||
    !props.tab.native ||
    !vaulted(props.tab)
  )
    return
  clearReconnect()
  reconnectAttempt.value = 0
  if (delayMs <= 0) {
    if (props.tab.tmuxSession) emit('reattachTmux', props.tab.tmuxSession)
    else emit('retry')
  } else {
    reconnectTimer = window.setTimeout(() => {
      clearReconnect()
      if (!disposed && !manualStop && props.settings.autoReconnect && notice.value) {
        if (props.tab.tmuxSession) emit('reattachTmux', props.tab.tmuxSession)
        else emit('retry')
      }
    }, delayMs)
  }
}

async function checkConnectionAlive() {
  if (
    disposed ||
    probeInFlight ||
    notice.value ||
    !props.tab.native ||
    props.tab.state !== 'ready'
  )
    return true
  const id = props.tab.id
  const current = session
  probeInFlight = true
  try {
    await invoke<number>('ssh_ping', { id })
    return true
  } catch {
    if (!disposed && session === current && props.tab.id === id && !notice.value) {
      current?.close()
      notice.value = '休眠或网络切换后连接已中断，正在恢复…'
      emit('status', id, 'ended')
      reconnectAttempt.value = 0
      scheduleAutoReconnect()
    }
    return false
  } finally {
    probeInFlight = false
  }
}

function onOnline() {
  triggerReconnect(250)
}

function onOffline() {
  if (!disposed && !manualStop && notice.value && props.settings.autoReconnect && props.tab.native && vaulted(props.tab)) {
    clearReconnect()
    waitingForNetwork.value = true
  }
}

const suggestionPool = computed(() => {
  const historySet = new Set(props.commandHistory ?? [])
  const seen = new Set<string>()
  const entries: { text: string; lower: string; fromHistory: boolean }[] = []
  const push = (item: string) => {
    if (!item || seen.has(item)) return
    seen.add(item)
    entries.push({ text: item, lower: item.toLowerCase(), fromHistory: historySet.has(item) })
  }
  for (const c of props.commandHistory ?? []) push(c)
  for (const s of props.snippets ?? []) if (s.command) push(s.command)
  for (const c of commonCommands) push(c)
  return entries
})

const suggestions = computed(() => {
  if (!props.settings.commandAssist || !props.active || props.tab.state !== 'ready') return []
  if (privateCommand(typedLine.value)) return []
  const prefix = typedLine.value.trimStart()
  if (prefix.length < 2) return []
  const lower = prefix.toLowerCase()
  const out: { text: string; fromHistory: boolean }[] = []
  for (const item of suggestionPool.value) {
    if (item.lower.startsWith(lower) && item.text.length > prefix.length) {
      out.push({ text: item.text, fromHistory: item.fromHistory })
      if (out.length >= 4) break
    }
  }
  return out
})

function applySuggestion(cmd: string) {
  if (props.tab.state !== 'ready' || notice.value || disposed || appOwnsScreen()) return
  if (inputPrompt() || running) return
  const current = typedLine.value.trimStart()
  if (cmd.toLowerCase().startsWith(current.toLowerCase())) {
    const suffix = cmd.slice(current.length)
    if (suffix) {
      session?.send(suffix).catch(() => {})
      typedLine.value = cmd
    }
  } else {
    session?.send('\x15' + cmd).catch(() => {})
    typedLine.value = cmd
  }
  term.focus()
}
const palette = () => {
  const darkScroll = {
    scrollbarSliderBackground: 'rgba(148, 163, 184, 0.28)',
    scrollbarSliderHoverBackground: 'rgba(148, 163, 184, 0.48)',
    scrollbarSliderActiveBackground: 'rgba(148, 163, 184, 0.65)',
  }
  const lightScroll = {
    scrollbarSliderBackground: 'rgba(71, 85, 105, 0.26)',
    scrollbarSliderHoverBackground: 'rgba(71, 85, 105, 0.46)',
    scrollbarSliderActiveBackground: 'rgba(71, 85, 105, 0.62)',
  }
  switch (props.settings.terminalScheme) {
    case 'tokyo-night':
      return {
        background: '#111524',
        foreground: '#c0caf5',
        cursor: '#7aa2f7',
        selectionBackground: '#33467c',
        blue: '#7aa2f7',
        green: '#9ece6a',
        red: '#f7768e',
        ...darkScroll,
      }
    case 'one-dark':
      return {
        background: '#1e222a',
        foreground: '#abb2bf',
        cursor: '#528bff',
        selectionBackground: '#3e4451',
        blue: '#61afef',
        green: '#98c379',
        red: '#e06c75',
        ...darkScroll,
      }
    case 'dracula':
      return {
        background: '#1e1f29',
        foreground: '#f8f8f2',
        cursor: '#bd93f9',
        selectionBackground: '#44475a',
        blue: '#8be9fd',
        green: '#50fa7b',
        red: '#ff5555',
        ...darkScroll,
      }
    case 'matrix':
      return {
        background: '#090d0a',
        foreground: '#69f09c',
        cursor: '#38e878',
        selectionBackground: '#1b472b',
        blue: '#4fd1c5',
        green: '#52ff8f',
        red: '#ff6b6b',
        ...darkScroll,
      }
    case 'solarized-light':
      return {
        background: '#fdf6e3',
        foreground: '#586e75',
        cursor: '#268bd2',
        selectionBackground: '#eee8d5',
        blue: '#268bd2',
        green: '#859900',
        red: '#dc322f',
        brightBlack: '#657b83',
        ...lightScroll,
      }
    default:
      return props.settings.dark
        ? {
            background: '#0e121a',
            foreground: '#dce4f4',
            cursor: '#85b6ff',
            selectionBackground: '#334d79',
            blue: '#7199ff',
            green: '#67d5ac',
            red: '#ff818d',
            ...darkScroll,
          }
        : {
            background: '#fbfcff',
            foreground: '#17223b',
            cursor: '#2468e7',
            selectionBackground: '#c4d9ff',
            blue: '#2155c9',
            green: '#147957',
            red: '#b52041',
            brightBlack: '#606f84',
            ...lightScroll,
          }
  }
}
function theme() {
  const colors = palette()
  return { ...colors, cursorAccent: colors.background, overviewRulerBorder: 'transparent' }
}
const term = new Terminal({
  cursorStyle: props.settings.cursorStyle,
  cursorBlink: props.settings.blink,
  fontFamily: props.settings.terminalFontFamily,
  fontSize: props.settings.fontSize,
  lineHeight: props.settings.lineHeight,
  scrollback: props.settings.scrollback,
  overviewRuler: { width: 8 },
  smoothScrollDuration: 0,
  theme: theme(),
  allowProposedApi: false,
  minimumContrastRatio: 4.5,
})
const fit = new FitAddon(),
  search = new SearchAddon()
let webglAddon: { dispose(): void } | undefined
let webglFailed = false
let webglLoading = false

async function syncWebglRenderer() {
  const want = props.active && props.settings.webglRenderer && !webglFailed && !disposed
  if (!want) {
    if (webglAddon) {
      try {
        webglAddon.dispose()
      } catch {}
      webglAddon = undefined
    }
    return
  }
  if (webglAddon || webglLoading || !term.element) return
  webglLoading = true
  try {
    const { WebglAddon } = await import('@xterm/addon-webgl')
    if (disposed || !props.active || !props.settings.webglRenderer || !term.element) return
    const addon = new WebglAddon()
    addon.onContextLoss(() => {
      try {
        addon.dispose()
      } catch {}
      if (webglAddon === addon) webglAddon = undefined
      webglFailed = true
    })
    term.loadAddon(addon)
    webglAddon = addon
  } catch {
    webglFailed = true
  } finally {
    webglLoading = false
  }
}
let session: ReturnType<typeof openSession> | undefined
let highlighter = createAnsiHighlighter(props.settings.highlightRules)
let decoder = new TextDecoder('utf-8')
let disposed = false,
  frame = 0
let primaryApp = false
let wheelRemainder = 0

// Inspect the parsed line, including prompts split over chunks or wrapped by xterm.
function renderedInput() {
  const b = term.buffer.active
  let row = b.baseY + b.cursorY
  let line = b.getLine(row)
  let text = line?.translateToString(true, 0, b.cursorX) ?? ''
  while (line?.isWrapped && row > 0 && text.length < 512) {
    line = b.getLine(--row)
    text = (line?.translateToString(false) ?? '') + text
  }
  return text
}
function inputPrompt() {
  return interactivePrompt(renderedInput())
}
const promptView = shallowRef<ReturnType<typeof longPrompt>>()
const assistAbove = shallowRef(false)
const atBottom = shallowRef(true)
const splitPrompt = shallowRef(false)
const promptDismissed = shallowRef(false)
const restorePrompt = shallowRef(false)
const enableSplit = " if [ -n \"${BASH_VERSION-}\" ] && [ -z \"${__NOVASHELL_PS1+x}\" ]; then __NOVASHELL_PS1=$PS1; PS1=$PS1'\\n└─ '; fi"
const undoSplit = " if [ -n \"${BASH_VERSION-}\" ] && [ \"${__NOVASHELL_PS1+x}\" = x ]; then PS1=$__NOVASHELL_PS1; unset __NOVASHELL_PS1; fi"

function scheduleRefreshPrompt() {
  if (promptFrame || disposed || !props.active) return
  promptFrame = requestAnimationFrame(() => {
    promptFrame = 0
    if (!disposed && props.active) refreshPrompt()
  })
}

function refreshPrompt() {
  if (!props.active) return
  const b = term.buffer.active
  atBottom.value = b.viewportY === b.baseY
  assistAbove.value = b.cursorY >= term.rows / 2
  promptView.value = undefined
  restorePrompt.value = false
  if (!atBottom.value || !props.tab.native || disposed || notice.value || running || appOwnsScreen()) return
  const index = b.baseY + b.cursorY
  let start = index
  let end = index
  const line = b.getLine(index)
  if (!line) return
  let left = line.translateToString(false, 0, b.cursorX)
  let right = line.translateToString(true, b.cursorX)
  while (start > 0 && b.getLine(start)?.isWrapped && left.length < 4096) {
    left = (b.getLine(--start)?.translateToString(false) ?? '') + left
  }
  if (splitPrompt.value && left === '└─ ' && !right) {
    restorePrompt.value = true
    return
  }
  if (promptDismissed.value || !left.includes('@')) return
  while (b.getLine(end + 1)?.isWrapped && right.length < 4096) {
    right += b.getLine(++end)?.translateToString(!b.getLine(end + 1)?.isWrapped) ?? ''
  }
  const view = longPrompt(left, right, term.cols)
  if (view && !interactivePrompt(left) && !privateCommand(view.before + view.after)) promptView.value = view
}

async function togglePrompt() {
  const restore = restorePrompt.value
  const id = props.tab.id
  const current = session
  const command = restore ? undoSplit : enableSplit
  const eligible = () => !disposed && current === session && props.tab.id === id && !notice.value &&
    props.tab.state === 'ready' && !typedLine.value && !running && !appOwnsScreen() && !props.broadcasting &&
    (restore ? restorePrompt.value : promptView.value?.before === '' && !promptView.value.after)
  if (!current || !eligible()) return
  if (!(await askConfirm({
    title: restore ? '恢复 Bash 提示符' : '启用 Bash 双行提示符',
    message: '请确认当前是空闲的 Bash 命令行。以下命令只修改当前 Shell 的提示符，不写入配置文件。',
    detail: command, confirmText: restore ? '恢复' : '启用双行',
  }))) return
  refreshPrompt()
  if (!eligible()) return
  try {
    await current.send(command + '\r')
    if (current === session) {
      splitPrompt.value = !restore
      refreshPrompt()
      if (props.active) focus()
    }
  } catch {
    emit('notify', '调整提示符失败，请检查当前连接')
  }
}
function usesAppKeys() {
  const modes = term.modes
  return modes.applicationCursorKeysMode && modes.applicationKeypadMode && modes.sendFocusMode
}
function appOwnsScreen() {
  return (
    term.buffer.active.type === 'alternate' ||
    term.modes.mouseTrackingMode !== 'none' ||
    (primaryApp && usesAppKeys())
  )
}
function onWheel(event: WheelEvent) {
  // xterm handles alternate buffers and mouse protocols itself. Only emulate
  // its cursor-key fallback for a full-screen application on the primary buffer.
  if (
    !primaryApp ||
    term.buffer.active.type !== 'normal' ||
    !usesAppKeys() ||
    term.modes.mouseTrackingMode !== 'none' ||
    !event.deltaY ||
    disposed ||
    notice.value
  ) return
  event.preventDefault()
  event.stopPropagation()
  if (event.ctrlKey || event.metaKey || event.shiftKey) return
  if (wheelRemainder * event.deltaY < 0) wheelRemainder = 0
  // Accumulate touchpad deltas and map a 120 px wheel tick to three lines.
  if (event.deltaMode === WheelEvent.DOM_DELTA_PIXEL) wheelRemainder += event.deltaY / 40
  else if (event.deltaMode === WheelEvent.DOM_DELTA_PAGE) wheelRemainder += event.deltaY * term.rows
  else wheelRemainder += event.deltaY
  const lines = Math.trunc(wheelRemainder)
  wheelRemainder -= lines
  if (lines) term.input((lines < 0 ? '\x1bOA' : '\x1bOB').repeat(Math.min(Math.abs(lines), term.rows)))
}
function refit() {
  if (viewport.value?.clientWidth && viewport.value.clientHeight && !disposed) fit.fit()
}
const observer = new ResizeObserver(() => {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(refit)
})
function focus() {
  if (!finding.value) term.focus()
}
function find(direction = 1) {
  if (!query.value) {
    term.clearSelection()
    missing.value = false
    return
  }
  missing.value = direction === 1 ? !search.findNext(query.value) : !search.findPrevious(query.value)
}
function toggleFind() {
  finding.value = !finding.value
  if (finding.value)
    nextTick(() => {
      searchInput.value?.focus()
      searchInput.value?.select()
    })
  else {
    term.clearSelection()
    term.focus()
  }
}
async function copy(silent = false) {
  if (!term.hasSelection()) {
    if (!silent) emit('notify', '请先选中需要复制的内容')
    return
  }
  try {
    await navigator.clipboard.writeText(term.getSelection())
    emit('notify', silent ? '已自动复制所选内容' : '已复制所选内容')
  } catch {
    if (!silent) emit('notify', '无法访问剪贴板')
  }
}
function guardCommand(command: string, broadcast = false) {
  const enabled = props.settings.dangerGuard === 'all' ||
    (props.settings.dangerGuard === 'prod' && (props.tab.env === 'prod' || (broadcast && props.broadcasting)))
  return enabled ? detectDangerousCommand(command) : null
}
async function confirmText(data: string) {
  if (inputPrompt()) {
    if (/[\x00-\x1f\x7f]/.test(data)) {
      emit('notify', '交互提示中不允许粘贴多行或控制字符')
      return false
    }
    return true
  }
  const risk = !appOwnsScreen() && data.split(/[\r\n]/).some(line => guardCommand(line, true))
  if (risk) return askConfirm({
    title: '粘贴含高危命令', message: [endpoint(props.tab), ...(props.broadcastHosts ?? [])].join('、'),
    detail: data, danger: true, confirmText: '确认粘贴',
  })
  if (!props.settings.confirmMultilinePaste || !/[\r\n\u001b]/.test(data)) return true
  const preview = data.length > 240 ? data.slice(0, 240) + '…' : data
  return askConfirm({
    title: '确认粘贴多行内容',
    message: `即将向 ${endpoint(props.tab)} 粘贴多行文字或控制字符，可能立即触发命令执行。`,
    detail: preview,
    confirmText: '确认粘贴',
  })
}
async function pasteText(text: string) {
  if (!text || !props.active || props.tab.state !== 'ready' || disposed || notice.value) return
  const id = props.tab.id
  const targets = (props.broadcastHosts ?? []).join('、')
  const prompt = inputPrompt()
  const screen = appOwnsScreen()
  if (!(await confirmText(text))) return
  if (disposed || !props.active || notice.value || props.tab.id !== id || props.tab.state !== 'ready' ||
      prompt !== inputPrompt() || screen !== appOwnsScreen() || targets !== (props.broadcastHosts ?? []).join('、')) return
  term.focus()
  term.paste(text)
}
async function pasteClipboard(plain: boolean) {
  const id = props.tab.id
  const prompt = inputPrompt()
  try {
    const text = await navigator.clipboard.readText()
    if (props.tab.id !== id || prompt !== inputPrompt()) return
    await pasteText(plain && !prompt ? formatPlainPaste(text) : text)
  } catch {
    emit('notify', '无法访问剪贴板，请使用系统粘贴快捷键')
  }
}
function pasteRaw() { return pasteClipboard(false) }
function pastePlain() { return pasteClipboard(true) }
function paste() {
  return pasteRaw()
}
function selectAll() {
  term.selectAll()
  term.focus()
}
function onViewportMouseUp(e: MouseEvent) {
  if (e.button !== 0) return
  if (term.hasSelection()) {
    const selected = term.getSelection().trim()
    if (!selected) {
      selBubble.value = undefined
      return
    }
    if (props.settings.copyOnSelect) {
      void copy(true)
      selBubble.value = undefined
      return
    }
    const paneRect = viewport.value?.parentElement?.getBoundingClientRect()
    if (paneRect) {
      const x = Math.max(8, Math.min(e.clientX - paneRect.left - 80, paneRect.width - 220))
      const y = Math.max(8, e.clientY - paneRect.top - 42)
      selBubble.value = { x, y, text: selected }
    }
  } else {
    selBubble.value = undefined
  }
}
function findSelected() {
  const txt = selBubble.value?.text
  selBubble.value = undefined
  if (!txt) return
  query.value = txt.slice(0, 120)
  finding.value = true
  void nextTick(() => {
    find(1)
    searchInput.value?.focus()
  })
}
function saveSelectedSnippet() {
  const txt = selBubble.value?.text
  selBubble.value = undefined
  if (!txt) return
  const clean = formatPlainPaste(txt)
  if (clean) emit('saveSnippet', clean)
}
function onContextMenu(e: MouseEvent) {
  emit('activate')
  if (!e.shiftKey && term.modes.mouseTrackingMode !== 'none') return
  if (props.settings.rightClick === 'paste-plain') {
    void pastePlain()
    return
  }
  if (props.settings.rightClick === 'paste-raw') {
    void pasteRaw()
    return
  }
  const hasSelection = term.hasSelection()
  const isRemoteReady = !!props.tab.native && props.tab.state === 'ready'
  const items: MenuItem[] = [
    {
      id: 'copy',
      label: '复制所选',
      hint: 'Ctrl+⇧+C',
      icon: Copy,
      disabled: !hasSelection,
      action: () => void copy(),
    },
    {
      id: 'paste-plain',
      label: '粘贴（纯文本）',
      hint: 'Ctrl+⇧+Alt+V',
      icon: ClipboardType,
      disabled: props.tab.state !== 'ready',
      action: () => void pastePlain(),
    },
    {
      id: 'paste-raw',
      label: '粘贴（保留原格式）',
      hint: 'Ctrl+⇧+V',
      icon: Clipboard,
      disabled: props.tab.state !== 'ready',
      action: () => void pasteRaw(),
    },
    { id: 'sep-1', separator: true },
    { id: 'logs', label: '终端日志 · 精简长行', icon: Rows2, action: openLogs },
    { id: 'blocks', label: '命令记录与耗时', icon: Activity, action: () => { blocksOpen.value = true } },
    {
      id: 'copy-last',
      label: '复制上次命令及输出',
      icon: ClipboardCheck,
      action: () => void copyLastOutput(),
    },
    {
      id: 'add-bm',
      label: '在此行添加输出书签',
      icon: Bookmark,
      action: addBookmark,
    },
    { id: 'select-all', label: '全选终端输出', icon: TextSelect, action: selectAll },
    { id: 'find', label: '终端内查找', hint: 'Ctrl+⇧+G', icon: Search, action: toggleFind },
    { id: 'clear', label: '清除滚屏', icon: Eraser, action: clear },
    { id: 'export', label: '导出滚屏文本', icon: Download, action: () => void exportLog() },
    ...(props.tab.native
      ? [
          { id: 'sep-remote', separator: true },
          {
            id: 'upload',
            label: '上传文件到当前目录',
            icon: Upload,
            disabled: !isRemoteReady,
            action: () => emit('upload'),
          },
          {
            id: 'sftp',
            label: 'SFTP 文件面板',
            hint: 'Ctrl+⇧+S',
            icon: FolderOpen,
            disabled: !isRemoteReady,
            action: () => emit('dock', 'files'),
          },
          {
            id: 'metrics',
            label: '系统信息监控',
            hint: 'Ctrl+⇧+M',
            icon: Activity,
            disabled: !isRemoteReady,
            action: () => emit('dock', 'metrics'),
          },
          {
            id: 'tunnels',
            label: 'SSH 端口转发与隧道',
            icon: Cable,
            disabled: !isRemoteReady,
            action: () => emit('dock', 'tunnels'),
          },
        ]
      : []),
    { id: 'sep-pane', separator: true },
    {
      id: 'split-h',
      label: '左右分屏',
      hint: 'Ctrl+⇧+D',
      icon: Columns2,
      action: () => emit('splitPane', false),
    },
    {
      id: 'split-v',
      label: '上下分屏',
      hint: 'Ctrl+⇧+E',
      icon: Rows2,
      action: () => emit('splitPane', true),
    },
    { id: 'duplicate', label: '复制当前会话', icon: CopyPlus, action: () => emit('duplicate') },
    {
      id: 'retry',
      label: '重新连接',
      hint: 'Ctrl+⇧+R',
      icon: RotateCw,
      action: () => emit('retry'),
    },
  ]
  void ctxMenu.value?.open(e.clientX, e.clientY, items, '终端右键菜单')
}
function guardPaste(e: ClipboardEvent) {
  const text = e.clipboardData?.getData('text/plain') ?? ''
  if (text) {
    e.preventDefault()
    e.stopImmediatePropagation()
    void pasteText(text)
  }
}
function insert(command: string) {
  if (inputPrompt() || running || notice.value || disposed) {
    emit('notify', '当前会话正在交互或尚未就绪，未插入命令')
    return false
  }
  if (
    props.tab.state !== 'ready' ||
    appOwnsScreen() ||
    /[\x00-\x1f\x7f]/.test(command)
  )
    return false
  term.paste(command)
  return true
}
async function execute(command: string) {
  if (props.tab.state !== 'ready' || notice.value || disposed || /[\x00-\x1f\x7f]/.test(command)) return false
  if (appOwnsScreen()) {
    emit('notify', '全屏程序运行中，未发送终端命令')
    focus()
    return false
  }
  const id = props.tab.id
  if (inputPrompt() || running || typedLine.value) {
    emit('notify', '请先完成当前输入或运行中的命令')
    return false
  }
  const risk = guardCommand(command)
  if (risk && !(await askConfirm({
    title: '确认高危快捷命令', message: endpoint(props.tab) + ' · ' + risk.reason,
    detail: command, danger: true, confirmText: '确认执行',
  }))) return false
  if (disposed || props.tab.id !== id || notice.value || appOwnsScreen() || inputPrompt() || running || typedLine.value) return false
  typedLine.value = ''
  const current = session
  if (!current) return false
  recordCmdMark(command.trim())
  try {
    await current.send(command + '\r')
  } catch {
    emit('notify', '命令发送失败，请检查连接和远端执行状态')
    return false
  }
  if (disposed || props.tab.id !== id || notice.value) return false
  if (props.active) term.focus()
  return true
}
function sendBroadcast(data: string) {
  if (props.tab.state !== 'ready' || notice.value || disposed || appOwnsScreen() || inputPrompt())
    return false
  const current = session
  if (!current) return false
  current.send(data).catch(() => {})
  return true
}
// OSC 133 signals completion when available. Other shells may print only
// a prompt, or pause for rm -i / sudo before any change is made.
let filesPending = false
let filesTimer = 0
function resetFileChange() {
  filesPending = false
  window.clearTimeout(filesTimer)
}
function finishFileChange() {
  if (!filesPending) return
  resetFileChange()
  if (!disposed && !notice.value) emit('filesChanged', props.tab.id)
}
function scheduleFileRefresh() {
  window.clearTimeout(filesTimer)
  filesTimer = window.setTimeout(() => {
    if (!filesPending || disposed || notice.value || running || inputPrompt()) return
    emit('filesChanged', props.tab.id)
    // Keep listening for the final prompt after a slow command.
    filesTimer = window.setTimeout(resetFileChange, 60000)
  }, 650)
}
function atShellPrompt() {
  const b = term.buffer.normal
  const line = b.getLine(b.baseY + b.cursorY)?.translateToString(true) ?? ''
  return /[#$%❯]\s*$|^└─\s*$/u.test(line)
}
const snapshotReader = shallowRef(false)
const autoReading = shallowRef(false)
let tailTimer = 0
function cancelTailReader() {
  snapshotReader.value = false
  window.clearTimeout(tailTimer)
  tailTimer = 0
  if (autoReading.value) closeLogs(false)
}
function closeLogs(stopFollowing = false) {
  const shouldInterrupt =
    stopFollowing && autoReading.value && !snapshotReader.value && !disposed && !notice.value && !atShellPrompt()
  snapshotReader.value = false
  autoReading.value = false
  logsOpen.value = false
  if (shouldInterrupt) {
    session?.send('\x03').catch(() => emit('notify', '停止跟踪失败，请检查连接'))
  }
  if (!disposed && props.active) nextTick(focus)
}
function scheduleTailReader(command: string) {
  cancelTailReader()
  const mode = logCommand(command)
  if (!props.settings.autoTailLogs || !props.active || props.broadcasting || !mode) return
  snapshotReader.value = mode === 'snapshot'
  const id = props.tab.id
  // Give the shell a chance to return an error or ask for credentials.
  tailTimer = window.setTimeout(() => {
    tailTimer = 0
    if (disposed || id !== props.tab.id || !props.active || props.broadcasting || !props.settings.autoTailLogs ||
        notice.value || logsOpen.value || appOwnsScreen() || inputPrompt() || document.querySelector('dialog[open]')) return
    if (!snapshotReader.value && atShellPrompt()) return
    autoReading.value = true
    logsOpen.value = true
  }, 350)
}
function interruptTail() {
  if (!autoReading.value || !props.active || notice.value || disposed) return
  closeLogs(true)
}

function openLogs() {
  if (appOwnsScreen()) return emit('notify', '请先退出全屏程序')
  logsOpen.value = true
}

// Read only when the viewer is open. Join soft wraps, never real line breaks.
function readTerminalLog() {
  const buffer = term.buffer.normal
  const start = autoReading.value ? Math.max(0, lastCmdMark?.line ?? 0) : 0
  const rows: string[] = []
  let continued = false
  let count = 0
  let cells = 0
  for (let i = buffer.length - 1; i >= start && count < 1500; i--) {
    const line = buffer.getLine(i)
    if (!line) break
    const text = line.translateToString(true)
    if (rows.length || text) {
      rows.push(text + (continued || !rows.length ? '' : '\n'))
      cells += text.length
      continued = line.isWrapped
      if (!continued) count++
      if (cells > 524288) {
        rows.push('… 较早的终端内容已省略 …\n')
        break
      }
    }
  }
  return rows.reverse().join('')
}

async function exportLog() {
  const buffer = term.buffer.normal
  const lines: string[] = []
  for (let i = 0; i < buffer.length; i++) {
    const line = buffer.getLine(i)
    if (!line) continue
    const text = line.translateToString(true)
    if (line.isWrapped && lines.length) lines[lines.length - 1] += text
    else lines.push(text)
  }
  try {
    if (await invoke('export_text', { data: lines.join('\r\n'), kind: 'scrollback' }))
      emit('notify', '已导出终端文本')
  } catch (e) {
    emit('notify', String(e))
  }
}
function clear() {
  if (appOwnsScreen()) emit('notify', '全屏程序运行中，已保留当前画面')
  else term.clear()
  term.focus()
}
function begin() {
  resetFileChange()
  cancelTailReader()
  logsOpen.value = false
  if (disposed) return
  if (session) {
    session.close()
    // Restoring an alternate screen on a normal prompt also restores the old
    // cursor position. Leave normal mode alone, then append below all output.
    const normal = term.buffer.normal
    let row = term.rows - 1
    while (row > normal.cursorY && !normal.getLine(normal.baseY + row)?.translateToString(true)) row--
    const restore = term.buffer.active.type === 'alternate' ? '\x1b[?1049l' : ''
    // A broken connection won't send Vim's mouse teardown. DECSTR alone leaves tracking active.
    const resetMouse = '\x1b[?9;1000;1002;1003;1006;1016l'
    term.write(
      restore + resetMouse + '\x1b[!p\x1b[0m\x1b[r\x1b[' + (row + 1) + ';1H\r\n\x1b[90m──── 新会话 ────\x1b[0m\r\n',
    )
  }
  const id = props.tab.id
  clearReconnect()
  pendingWriteText = ''
  pendingWriteAcks = []
  pendingEndReason = ''
  termWriting = false
  lastSentCols = term.cols
  lastSentRows = term.rows
  notice.value = ''
  typedLine.value = ''
  manualStop = false
  splitPrompt.value = promptDismissed.value = restorePrompt.value = false
  promptView.value = undefined
  primaryApp = false
  running?.marker.dispose()
  running = undefined
  lastCmdMark?.dispose()
  lastCmdMark = undefined
  pendingLabel = ''
  blocks.value = []
  highlighter.reset()
  decoder = new TextDecoder('utf-8')
  const valid = () => !disposed && props.tab.id === id
  function end(reason: string) {
    if (!valid() || notice.value) return
    resetFileChange()
    cancelTailReader()
    notice.value = reason
    typedLine.value = ''
    running?.marker.dispose()
    running = undefined
    pendingLabel = ''
    blocks.value = []
    lastCmdMark?.dispose()
    lastCmdMark = undefined
    emit('status', id, 'ended')
    scheduleAutoReconnect()
  }
  function flushPendingWrites() {
    if (!valid()) {
      pendingWriteText = ''
      pendingWriteAcks = []
      pendingEndReason = ''
      termWriting = false
      return
    }
    if (pendingWriteText) {
      const MAX_SLICE = 131_072
      let chunk: string
      let acks: (() => void)[]
      if (pendingWriteText.length > MAX_SLICE) {
        let cut = MAX_SLICE
        if (/[\ud800-\udbff]/.test(pendingWriteText[cut - 1])) cut++
        chunk = pendingWriteText.slice(0, cut)
        pendingWriteText = pendingWriteText.slice(cut)
        acks = []
      } else {
        chunk = pendingWriteText
        acks = pendingWriteAcks
        pendingWriteText = ''
        pendingWriteAcks = []
      }
      termWriting = true
      term.write(chunk, () => {
        for (const ack of acks) ack()
        flushPendingWrites()
      })
      return
    }
    termWriting = false
    if (pendingEndReason) {
      const reason = pendingEndReason
      pendingEndReason = ''
      end(reason)
    }
  }
  session = openSession(
    props.tab,
    term.cols,
    term.rows,
    (bytes, parsed) => {
      if (!valid()) return
      if (bytes.length) {
        // A UTF-8 character can straddle a buffer switch or the highlighting size limit.
        const text = decoder.decode(bytes, { stream: true })
        const highlight =
          props.settings.keywordHighlight &&
          bytes.byteLength <= 32768 &&
          !appOwnsScreen() &&
          !/\x1b\[\?(?:47|1047|1049|100[023])h/.test(text)
        const payload = highlight ? highlighter.process(text) : text
        if (!termWriting) {
          termWriting = true
          term.write(payload, () => {
            parsed()
            flushPendingWrites()
          })
        } else {
          pendingWriteText += payload
          pendingWriteAcks.push(parsed)
        }
      } else if (termWriting || pendingWriteText) {
        pendingEndReason = '会话已结束，历史输出已保留。'
      } else {
        end('会话已结束，历史输出已保留。')
      }
    },
    {
      keepaliveSec: props.settings.keepaliveSec,
      logDir: props.settings.autoLog ? props.settings.logDir : undefined,
    },
  )
  session.ready.then(
    () => {
      if (!valid() || notice.value) return
      reconnectAttempt.value = 0
      emit('status', id, 'ready')
      if (props.active) focus()
    },
    (err) => {
      if (!valid()) return
      const msg = String(err)
      if (requiresManualLogin(msg)) {
        manualStop = true
        clearReconnect()
      }
      if (msg.startsWith('MFA_REQUIRED:')) {
        end(msg.slice('MFA_REQUIRED:'.length) || '服务器要求输入动态验证码 (OTP)')
        emit('needMfa', msg.slice('MFA_REQUIRED:'.length))
        return
      }
      end(msg)
    },
  )
}
onMounted(() => {
  term.loadAddon(fit)
  term.loadAddon(search)
  term.parser.registerOscHandler(133, shellBoundary)
  term.parser.registerOscHandler(633, shellBoundary)
  term.parser.registerOscHandler(7, (value) => {
    if (props.tab.native && !disposed) {
      const path = reportedPath(value)
      if (path) emit('directory', path)
    }
    return true
  })
  const handleTitlePath = (value: string) => {
    if (props.tab.native && !disposed) {
      const path = extractPromptPath(value)
      if (path) emit('directory', path)
    }
    return false
  }
  term.parser.registerOscHandler(0, handleTitlePath)
  term.parser.registerOscHandler(2, handleTitlePath)
  term.open(viewport.value!)
  void syncWebglRenderer()
  // With t_ti/t_te disabled, Vim still sets scrolling margins (DECSTBM).
  // Application cursor keys alone are common at a shell prompt.
  term.parser.registerCsiHandler({ final: 'r' }, (params) => {
    if (params.length === 2 && term.buffer.active.type === 'normal' && usesAppKeys()) primaryApp = true
    return false
  })
  term.onWriteParsed(() => {
    if (primaryApp && (term.buffer.active.type !== 'normal' || !usesAppKeys())) primaryApp = false
    const owned = appOwnsScreen()
    if (filesPending) {
      if (atShellPrompt()) finishFileChange()
      else scheduleFileRefresh()
    }
    if (autoReading.value && (owned || inputPrompt())) cancelTailReader()
    scheduleRefreshPrompt()
    if (remoteScreen.value === owned) return
    remoteScreen.value = owned
    wheelRemainder = 0
    typedLine.value = ''
    selBubble.value = undefined
    bookmarksOpen.value = false
    highlighter.reset()
    // Vim may disable blinking via DEC mode 12 without restoring it on exit.
    if (!owned) {
      term.options.cursorStyle = props.settings.cursorStyle
      term.options.cursorBlink = props.settings.blink
    }
    if (owned && term.buffer.active.viewportY !== term.buffer.active.baseY) term.scrollToBottom()
  })
  // Ctrl+Click link provider for HTTP(S) URLs and remote Linux paths.
  term.registerLinkProvider({
    provideLinks(lineNumber, callback) {
      const line = term.buffer.active.getLine(lineNumber - 1)
      if (!line) return callback(undefined)
      const text = line.translateToString(true)
      const links: {
        range: { start: { x: number; y: number }; end: { x: number; y: number } }
        text: string
        activate: (e: MouseEvent, matched: string) => void
      }[] = []
      URL_RE.lastIndex = 0
      let m: RegExpExecArray | null
      while ((m = URL_RE.exec(text)) !== null) {
        const matched = m[0].replace(/[.,;!?]+$/, '')
        links.push({
          range: {
            start: { x: m.index + 1, y: lineNumber },
            end: { x: m.index + matched.length, y: lineNumber },
          },
          text: matched,
          activate(e, url) {
            if (!e.ctrlKey) return
            void invoke('open_external_url', { url }).catch((err) => emit('notify', String(err)))
          },
        })
      }
      if (props.tab.native) {
        REMOTE_PATH_RE.lastIndex = 0
        while ((m = REMOTE_PATH_RE.exec(text)) !== null) {
          const matched = m[1]
          const startIdx = m.index + m[0].indexOf(matched)
          links.push({
            range: {
              start: { x: startIdx + 1, y: lineNumber },
              end: { x: startIdx + matched.length, y: lineNumber },
            },
            text: matched,
            activate(e, p) {
              if (!e.ctrlKey) return
              emit('openRemotePath', p)
            },
          })
        }
      }
      callback(links.length ? links : undefined)
    },
  })
  refit()
  observer.observe(viewport.value!)
  window.addEventListener('online', onOnline)
  window.addEventListener('offline', onOffline)
  const sendToSession = (data: string | Uint8Array) => {
    const current = session
    current?.send(data).catch((err) => {
      if (!disposed && session === current && !notice.value) {
        notice.value = String(err)
        emit('status', props.tab.id, 'ended')
        current.close()
        scheduleAutoReconnect()
      }
    })
  }
  const sendNow = (data: string) => {
    sendToSession(data)
    if (props.broadcasting && props.active) emit('broadcast', data)
  }
  term.onBinary((report) => {
    if (notice.value || disposed) return
    // Legacy mouse coordinates are bytes, including values above 0x7f.
    sendToSession(Uint8Array.from(report, (c) => c.charCodeAt(0)))
  })
  let shellEdited = false
  term.onData((data) => {
    if (notice.value || disposed) return
    // Focus, device attributes and cursor position replies may precede Vim's first draw.
    // They belong to this PTY, never to command history or other broadcast targets.
    if (/^\x1b\[(?:[IO]|[?>][\d;]*c|\??\d+;\d+R)$/.test(data)) {
      sendToSession(data)
      return
    }
    if (tailTimer) cancelTailReader()
    if (data === '\t' || /^\x1b(?:\[|O)[ABCDHF]$/.test(data)) shellEdited = true
    if (data === '\x03' || data === '\x15') shellEdited = false
    if (appOwnsScreen() || inputPrompt() || running) {
      shellEdited = false
      typedLine.value = ''
      sendToSession(data)
      return
    }
    if (data === '\r' || data === '\n') {
      // History and Tab completion are performed remotely. Use the echoed
      // command only for the reader, never persist it or send it back.
      const echoed = shellEdited ? renderedInput().match(/^(?:\S+@[^#$]*[#$]|[#$❯]|└─)\s+(.+)$/u)?.[1] : undefined
      shellEdited = false
      const raw = typedLine.value
      const cmd = raw.trim()
      if (cmd === 'exit' || cmd === 'logout') manualStop = true
      const danger = guardCommand(cmd, true)
      const id = props.tab.id
      const targets = (props.broadcastHosts ?? []).join('、')
      if (danger) {
        void askConfirm({
          title: '高危生产命令拦截',
          message: `检测到风险操作：${danger.reason}。目标主机为「${label(props.tab)}」，确定要继续执行吗？`,
          detail: [danger.command, targets].filter(Boolean).join('\n'),
          confirmText: '确认执行',
          danger: true,
        }).then((ok) => {
          if (ok && !disposed && !notice.value && props.active && props.tab.id === id && !appOwnsScreen() && !inputPrompt() && !running && typedLine.value === raw && targets === (props.broadcastHosts ?? []).join('、')) {
            emit('command', raw)
            typedLine.value = ''
            recordCmdMark(raw, echoed || raw)
            sendNow(data)
          }
          term.focus()
        })
        return
      }
      if (cmd) emit('command', raw)
      if (cmd || echoed) recordCmdMark(raw, echoed || raw)
      typedLine.value = ''
      sendNow(data)
      return
    }
    // Keep bracketed paste markers on the wire but out of the command text.
    const input = data.replace(/^\x1b\[200~([\s\S]*)\x1b\[201~$/, '$1')
    if (data === '\x7f' || data === '\b') {
      typedLine.value = Array.from(typedLine.value).slice(0, -1).join('')
    } else if (/[\x00-\x1f\x7f]/.test(input) || input.length + typedLine.value.length > 8192) {
      typedLine.value = ''
    } else {
      typedLine.value += input
    }
    sendNow(data)
  })
  term.onScroll(scheduleRefreshPrompt)
  term.onResize(({ cols, rows }) => {
    scheduleRefreshPrompt()
    if (cols !== lastSentCols || rows !== lastSentRows) {
      lastSentCols = cols
      lastSentRows = rows
      session?.resize(cols, rows).catch(() => {})
    }
  })
  term.attachCustomKeyEventHandler((e) => {
    if (e.isComposing || e.keyCode === 229) return true
    if (e.type === 'keydown' && selBubble.value) selBubble.value = undefined
    if (e.altKey && !e.ctrlKey && !e.shiftKey && /^Digit[1-4]$/.test(e.code) && suggestions.value.length) {
      const idx = Number(e.code.slice(5)) - 1
      if (suggestions.value[idx]) {
        e.preventDefault()
        if (e.type === 'keydown') applySuggestion(suggestions.value[idx].text)
        return false
      }
    }
    if (props.settings.smartCopyPaste && e.ctrlKey && !e.shiftKey && !e.altKey && e.code === 'KeyC' && term.hasSelection()) {
      e.preventDefault()
      if (e.type === 'keydown') {
        void copy(true)
        term.clearSelection()
      }
      return false
    }
    if (
      props.settings.smartCopyPaste &&
      e.ctrlKey && !e.shiftKey && !e.altKey &&
      e.code === 'KeyV' && !appOwnsScreen()
    ) {
      e.preventDefault()
      if (e.type === 'keydown') void pasteRaw()
      return false
    }
    if (e.ctrlKey && e.shiftKey && e.code === 'KeyC') {
      e.preventDefault()
      if (e.type === 'keydown') void copy()
      return false
    }
    if (e.ctrlKey && e.shiftKey && e.code === 'KeyV') {
      e.preventDefault()
      if (e.type === 'keydown') e.altKey ? void pastePlain() : void pasteRaw()
      return false
    }
    return true
  })
  if (props.active) focus()
  begin()
})
watch(() => props.settings.autoReconnect, enabled => {
  if (!enabled) clearReconnect()
})
watch(() => props.tab.id, begin, { flush: 'post' })
watch(
  () => props.active,
  (active) => {
    if (!active) {
      cancelTailReader()
      selBubble.value = undefined
      promptView.value = undefined
      bookmarksOpen.value = false
    }
    if (active) {
      refit()
      scheduleRefreshPrompt()
      focus()
    }
  },
  { flush: 'post' },
)
watch(
  () => [props.settings.terminalScheme, props.settings.dark] as const,
  () => {
    term.options.theme = theme()
  },
)
watch(
  () => [props.settings.terminalFontFamily, props.settings.fontSize, props.settings.lineHeight] as const,
  ([fontFamily, fontSize, lineHeight]) => {
    term.options.fontFamily = fontFamily
    term.options.fontSize = fontSize
    term.options.lineHeight = lineHeight
    if (props.active) refit()
  },
)
watch(
  () => [props.settings.cursorStyle, props.settings.blink, props.settings.scrollback] as const,
  ([cursorStyle, blink, scrollback]) => {
    if (!appOwnsScreen()) {
      term.options.cursorStyle = cursorStyle
      term.options.cursorBlink = blink
    }
    term.options.scrollback = scrollback
  },
)
watch(
  () => JSON.stringify(props.settings.highlightRules),
  () => {
    highlighter = createAnsiHighlighter(props.settings.highlightRules)
  },
)
watch(
  () => [props.active, props.settings.webglRenderer] as const,
  () => {
    void syncWebglRenderer()
  },
)
onBeforeUnmount(() => {
  disposed = true
  if (webglAddon) {
    try {
      webglAddon.dispose()
    } catch {}
    webglAddon = undefined
  }
  resetFileChange()
  cancelTailReader()
  clearReconnect()
  pendingWriteText = ''
  pendingWriteAcks = []
  pendingEndReason = ''
  termWriting = false
  running?.marker.dispose()
  running = undefined
  lastCmdMark?.dispose()
  lastCmdMark = undefined
  blocks.value = []
  lineBookmarks.value = []
  window.removeEventListener('online', onOnline)
  window.removeEventListener('offline', onOffline)
  cancelAnimationFrame(frame)
  cancelAnimationFrame(promptFrame)
  observer.disconnect()
  session?.close()
  term.dispose()
})
defineExpose({
  openLogs,
  toggleFind,
  copy,
  copyLastOutput,
  addBookmark,
  paste,
  pastePlain,
  pasteRaw,
  selectAll,
  clear,
  insert,
  execute,
  sendBroadcast,
  focus,
  exportLog,
  checkConnectionAlive,
  triggerReconnect,
})
</script>
<template>
  <section
    class="pane"
    :class="{ split, active }"
    :style="{ background: theme().background }"
    :aria-label="endpoint(tab)"
    @pointerdown="emit('activate')"
    @focusin="emit('activate')"
  >
    <div v-if="envColor" class="env-strip" :style="{ background: envColor }" :title="hostColorLabel(tab)" />
    <div v-if="split" class="pane-head between">
      <span class="clip">{{ endpoint(tab) }}</span>
      <button
        type="button"
        class="pane-close"
        title="移出分屏"
        aria-label="移出分屏"
        @click.stop="emit('unsplit')"
      >
        <X :size="12" />
      </button>
    </div>
    <div
      class="viewport"
      :class="{ 'remote-screen': remoteScreen }"
      ref="viewport"
      @wheel.capture="onWheel"
      @paste.capture="guardPaste"
      @mousedown="selBubble = undefined"
      @mouseup="onViewportMouseUp"
      @contextmenu.prevent="selBubble = undefined; onContextMenu($event)"
    />
    <div v-if="lineBookmarks.length && !finding && !remoteScreen" class="bm-float">
      <button
        type="button"
        class="bm-trigger row"
        title="查看或跳转到终端输出书签"
        @click="bookmarksOpen = !bookmarksOpen"
      >
        <Bookmark :size="12" />{{ lineBookmarks.length }} 个书签
      </button>
      <div v-if="bookmarksOpen" class="bm-popover">
        <div class="between bm-pop-head">
          <span>输出书签</span>
          <button type="button" class="bm-clear" @click="lineBookmarks = []; bookmarksOpen = false">清空</button>
        </div>
        <div v-for="bm in lineBookmarks" :key="bm.id" class="bm-row row">
          <button type="button" class="bm-jump fill" :title="bm.preview" @click="jumpBookmark(bm.line)">
            <span class="bm-ln">L{{ bm.line + 1 }}</span>
            <span class="clip">{{ bm.preview }}</span>
            <small>{{ bm.time }}</small>
          </button>
          <button type="button" class="bm-del" title="删除书签" @click="removeBookmark(bm.id)"><X :size="11" /></button>
        </div>
      </div>
    </div>
    <div
      v-if="selBubble && !finding && !notice"
      class="sel-bubble row"
      :style="{ left: selBubble.x + 'px', top: selBubble.y + 'px' }"
      @mousedown.prevent
    >
      <button type="button" @click="selBubble = undefined; copy(true)"><Copy :size="12" />复制</button>
      <button type="button" @click="findSelected"><Search :size="12" />查找</button>
      <button type="button" @click="saveSelectedSnippet"><CodeXml :size="12" />存为命令</button>
    </div>
    <button
      v-if="!atBottom && !remoteScreen && !notice && tab.state === 'ready'"
      type="button"
      class="scroll-bottom-pill row"
      title="已向上浏览历史输出，点击立即回到底部"
      @mousedown.prevent
      @click="term.scrollToBottom(); term.focus()"
    >
      <ArrowDown :size="13" />回到最新输出
    </button>
    <div v-if="active && atBottom && !finding && !notice && !remoteScreen" class="assist-stack" :class="{ above: assistAbove }">
      <div v-if="promptView && (promptView.before || promptView.after)" class="command-preview row">
        <CodeXml :size="14" />
        <code>{{ promptView.before.slice(-120) }}<i></i>{{ promptView.after.slice(0, 60) }}</code>
      </div>
      <div v-else-if="(promptView || restorePrompt) && !typedLine && !broadcasting" class="prompt-actions row">
        <button type="button" @mousedown.prevent @click="togglePrompt" title="仅修改当前 Bash 会话的提示符">
          <Rows2 :size="14" />{{ restorePrompt ? '恢复单行' : 'Bash 双行提示符' }}
        </button>
        <button v-if="!restorePrompt" type="button" title="本次连接不再提示" @mousedown.prevent @click="promptDismissed = true; promptView = undefined"><X :size="13" /></button>
      </div>
    <div v-if="suggestions.length" class="cmd-assist row" role="region" aria-label="命令补全建议">
      <Sparkles :size="13" class="assist-icon" />
      <button
        v-for="(item, idx) in suggestions"
        :key="item.text"
        type="button"
        class="assist-pill"
        :title="`点击或按 Alt+${idx + 1} 补全命令（不会自动回车）`"
        @mousedown.prevent
        @click="applySuggestion(item.text)"
      >
        <kbd>Alt+{{ idx + 1 }}</kbd>
        <code class="clip">{{ item.text }}</code>
      </button>
    </div>
    </div>
    <form v-if="finding" class="find row" @submit.prevent="find()" @keydown.esc.stop="toggleFind">
      <input ref="searchInput" v-model="query" placeholder="查找终端输出" @input="missing = false" />
      <small v-if="missing">无结果</small>
      <button type="button" title="上一个" class="icon" @click="find(-1)"><ArrowUp /></button>
      <button title="下一个" class="icon"><ArrowDown /></button>
      <button type="button" title="关闭查找" class="icon" @click="toggleFind"><X /></button>
    </form>
    <div v-if="notice" class="notice row" role="status">
      <span>
        {{ notice }}
        <template v-if="waitingForNetwork">
          （当前网络已断开，恢复联网后将自动重连）
        </template>
        <template v-else-if="reconnectCountdown > 0">
          （将在 {{ reconnectCountdown }}s 后自动重连，第 {{ reconnectAttempt }}/5 次）
        </template>
      </span>
      <div class="row">
        <button
          v-if="reconnectCountdown > 0"
          type="button"
          class="secondary"
          @click="manualStop = true; clearReconnect()"
        >
          取消自动重连
        </button>
        <button
          v-if="tab.tmuxSession && tab.native"
          type="button"
          class="secondary"
          title="重新连接后一键接回 tmux 会话"
          @click="clearReconnect(); emit('reattachTmux', tab.tmuxSession)"
        >
          <Layers :size="14" />重连并接回 {{ tab.tmuxSession }}
        </button>
        <button class="secondary" @click="clearReconnect(); reconnectAttempt = 0; emit('retry')">
          <RotateCw />重新连接
        </button>
      </div>
    </div>
    <Transition name="connect-fade">
      <div v-if="!notice && tab.state === 'starting'" class="starting connecting-overlay" role="status" aria-live="polite">
        <div class="connecting-card">
          <Loader2 class="connecting-spin" :size="20" />
          <div class="connecting-meta">
            <strong class="clip">{{ label(tab) }}</strong>
            <small class="clip">{{ tab.local ? '正在启动本地终端…' : tab.protocol === 'serial' ? '正在打开串口连接…' : `正在连接 ${endpoint(tab)}…` }}</small>
          </div>
        </div>
      </div>
    </Transition>
    <ContextMenu ref="ctxMenu" />
  <LogViewer v-if="logsOpen" :session-name="endpoint(tab)" :read-terminal="readTerminalLog" :following-tail="autoReading && !snapshotReader" @interrupt="interruptTail" @detach="closeLogs(false)" @close="closeLogs(true)" />
  <Modal v-if="blocksOpen" title="命令记录与耗时" @close="blocksOpen = false">
    <p>需要 Shell 发送 OSC 133 或 633 执行标记。仅保留本次连接最近 30 条，每条最多展示末尾 80 行。</p>
    <button class="secondary" @click="blocks = []">清空记录</button>
    <details v-for="(block, i) in blocks" :key="i" style="margin:12px 0">
      <summary>{{ block.name }} · {{ block.durationMs }} ms · 退出码 {{ block.code }}</summary>
      <pre style="max-height:32vh;overflow:auto;user-select:text">{{ block.output || '无输出或已超出回滚区' }}</pre>
    </details>
  </Modal>
  </section>
</template>
<style scoped>
.pane {
  display: flex;
  flex: 1 1 0;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: #fbfcff;
  position: relative;
}
.env-strip {
  height: 2px;
  flex: none;
  width: 100%;
}
.pane.night {
  background: #0e121a;
}
.split {
  border: 1px solid var(--line);
}
.split.active {
  border-color: var(--accent);
}
.pane-head {
  padding: 4px 10px;
  font: 12px var(--mono);
  color: var(--muted);
  background: var(--side);
  gap: 6px;
}
.pane-close {
  width: 20px;
  height: 20px;
  padding: 0;
  color: var(--muted);
  border-radius: 4px;
}
.pane-close:hover {
  background: var(--hover);
  color: var(--danger);
}
.scroll-bottom-pill {
  position: absolute;
  right: 18px;
  bottom: 16px;
  z-index: 6;
  gap: 5px;
  padding: 6px 12px;
  border-radius: 999px;
  background: var(--accent);
  color: #fff;
  font-size: 12px;
  font-weight: 600;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.32);
}
.scroll-bottom-pill:hover {
  background: var(--accent-hover);
  transform: translateY(-1px);
}
.sel-bubble {
  position: absolute;
  z-index: 6;
  padding: 3px;
  gap: 2px;
  border-radius: 8px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: 0 8px 24px #0004;
}
.sel-bubble button {
  padding: 3px 7px;
  font-size: 11.5px;
  gap: 4px;
  color: var(--ink);
}
.assist-stack {
  position: absolute;
  right: 12px;
  bottom: 10px;
  width: calc(100% - 24px);
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 4px;
  pointer-events: none;
  z-index: 4;
}
.assist-stack.above { top: 10px; bottom: auto; flex-direction: column-reverse; }
.command-preview, .prompt-actions, .cmd-assist {
  max-width: 100%;
  pointer-events: auto;
  padding: 4px 7px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--card) 94%, transparent);
  border: 1px solid var(--line);
  box-shadow: 0 6px 20px #0003;
  z-index: 4;
  gap: 5px;
  overflow-x: auto;
  scrollbar-width: none;
}
.command-preview {
  width: 100%;
  color: var(--blue);
  pointer-events: none;
  gap: 8px;
}
.command-preview code {
  color: var(--ink);
  font: 14px/1.45 var(--mono);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  max-height: 4.35em;
  overflow: hidden;
}
.command-preview i { border-left: 2px solid var(--blue); }
.prompt-actions button { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--blue); }
.assist-icon {
  color: var(--blue);
  flex: none;
}
.assist-pill {
  padding: 2px 7px;
  font-size: 11.5px;
  gap: 5px;
  border-radius: 6px;
  background: var(--page);
  border: 1px solid var(--line);
  max-width: 220px;
}
.assist-pill kbd {
  font-size: 10px;
  padding: 0 4px;
}
.assist-pill code {
  color: var(--ink);
  font-size: 11.5px;
}
.active .pane-head {
  color: var(--blue);
  background: var(--soft);
}
.viewport {
  min-width: 0;
  flex: 1;
  min-height: 0;
  overflow: hidden;
  margin: 10px 4px 6px 12px;
  user-select: text;
}
.viewport :deep(.xterm) {
  height: 100%;
  background: transparent;
}
/* xterm.js v6 renders scrolling via .xterm-scrollable-element; clear legacy #000 .xterm-viewport bar */
.viewport :deep(.xterm-viewport) {
  background-color: transparent !important;
  overflow: hidden !important;
  scrollbar-width: none;
}
/* The xterm thumb represents shell scrollback, never the remote file. */
.remote-screen :deep(.xterm-scrollable-element > .scrollbar.vertical),
.remote-screen :deep(.xterm-decoration-overview-ruler) {
  display: none;
}
.viewport :deep(.xterm-screen) {
  display: block;
}
.viewport :deep(.xterm-screen canvas) {
  display: block;
}
.find {
  position: absolute;
  top: 7px;
  right: 14px;
  width: min(380px, 92%);
  padding: 5px;
  background: var(--side);
  border: 1px solid var(--line);
  border-radius: 9px;
  gap: 3px;
  z-index: 4;
  box-shadow: var(--shadow);
}
.find input:not([type]) {
  padding: 6px;
}
.find small {
  white-space: nowrap;
}
.notice {
  padding: 9px 14px;
  background: var(--side);
  color: var(--muted);
  overflow-wrap: anywhere;
  justify-content: space-between;
}
.connecting-overlay {
  position: absolute;
  inset: 0;
  z-index: 8;
  display: flex;
  align-items: center;
  justify-content: center;
  background: inherit;
  pointer-events: none;
}
.connecting-card {
  display: flex;
  align-items: center;
  gap: 12px;
  max-width: min(360px, 86%);
  padding: 13px 18px;
  border-radius: 12px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: var(--shadow);
  color: var(--ink);
}
.connecting-spin {
  color: var(--accent);
  flex: none;
  animation: pane-spin 0.9s linear infinite;
}
@keyframes pane-spin {
  to {
    transform: rotate(360deg);
  }
}
.connecting-meta {
  display: grid;
  gap: 2px;
  min-width: 0;
}
.connecting-meta strong {
  font-size: 13px;
  font-weight: 600;
}
.connecting-meta small {
  font: 11.5px var(--mono);
  color: var(--muted);
}
.connect-fade-leave-active {
  transition: opacity 0.16s ease;
}
.connect-fade-leave-to {
  opacity: 0;
}
.notice span {
  max-height: 80px;
  overflow: auto;
  user-select: text;
  color: var(--danger);
}
.bm-float {
  position: absolute;
  top: 8px;
  right: 12px;
  z-index: 15;
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 5px;
}
.bm-trigger {
  gap: 4px;
  padding: 3px 9px;
  border-radius: 99px;
  font-size: 11px;
  background: color-mix(in srgb, var(--card) 92%, transparent);
  border: 1px solid color-mix(in srgb, var(--accent) 36%, var(--line));
  color: var(--blue);
  box-shadow: 0 4px 12px #0003;
}
.bm-popover {
  width: 280px;
  max-height: 210px;
  overflow: auto;
  border-radius: 9px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: 0 10px 26px #0005;
  padding: 6px;
  display: grid;
  gap: 4px;
}
.bm-pop-head {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--sub);
  padding: 2px 4px 4px;
  border-bottom: 1px solid var(--line);
}
.bm-clear {
  font-size: 11px;
  color: var(--danger);
  padding: 1px 5px;
}
.bm-row {
  gap: 3px;
}
.bm-jump {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  padding: 4px 5px;
  font-size: 11.5px;
  color: var(--ink);
  border-radius: 6px;
  text-align: left;
}
.bm-jump:hover {
  background: var(--soft);
  color: var(--blue);
}
.bm-ln {
  font: 600 10.5px var(--mono);
  color: var(--blue);
  flex: none;
}
.bm-jump small {
  margin-left: auto;
  color: var(--muted);
  font: 10px var(--mono);
  flex: none;
}
.bm-del {
  width: 20px;
  height: 20px;
  padding: 0;
  color: var(--muted);
}
.bm-del:hover {
  color: var(--danger);
}
</style>
