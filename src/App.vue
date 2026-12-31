<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  Bell,
  Bookmark,
  Clipboard,
  ClipboardCheck,
  ClipboardType,
  CodeXml,
  Columns2,
  Copy,
  CopyPlus,
  Download,
  Eraser,
  Highlighter,
  House,
  Layers,
  LayoutGrid,
  Lock,
  Minus,
  Monitor,
  Moon,
  PanelBottom,
  PanelLeft,
  PanelRight,
  Plus,
  Radio,
  RotateCw,
  Rows2,
  Search,
  ScrollText,
  Square,
  SquareTerminal,
  Sun,
  Terminal,
  Upload,
  X,
  XCircle,
} from 'lucide-vue-next'
import Dashboard from './Dashboard.vue'
import HostSidebar from './HostSidebar.vue'
import PasswordDialog from './PasswordDialog.vue'
import Modal from './Modal.vue'
import RemoteDock from './RemoteDock.vue'
import ContextMenu, { type MenuItem } from './ContextMenu.vue'
import ConfirmDialog from './ConfirmDialog.vue'
import QuickBar from './QuickBar.vue'
import LockOverlay from './LockOverlay.vue'
import UpdatePanel from './UpdatePanel.vue'
import { scheduleChecks, updates } from './useUpdates'
import { askConfirm } from './useConfirm'
import { pushAlert, useAlerts } from './useAlerts'
import { formatDuration } from './useTransferHistory'
import {
  engine,
  endpoint,
  hostColor,
  initial,
  key,
  label,
  vaulted,
  type Credentials,
  type DockMode,
  type Host,
  type ProbeResult,
  type SceneLayout,
  type Snippet,
  type Tab,
  type ThemeMode,
  type TunnelStatus,
  type WorkspaceScene,
} from './model'
import { shellQuote } from './safety'
import { useLibrary } from './useLibrary'
import { useSessions } from './useSessions'
import { useMemoryGuard } from './useMemoryGuard'
import { APP_SHORTCUT_LEGEND, resolveShortcutBinding, useAppShortcuts } from './useAppShortcuts'
const TerminalPane = defineAsyncComponent({
  loader: () => import('./TerminalPane.vue'),
  delay: 0,
})
const ConnectionForm = defineAsyncComponent(() => import('./ConnectionForm.vue'))
const Commands = defineAsyncComponent(() => import('./Commands.vue'))
const LibraryDialog = defineAsyncComponent(() => import('./LibraryDialog.vue'))
const Palette = defineAsyncComponent(() => import('./Palette.vue'))
const FleetMonitor = defineAsyncComponent(() => import('./FleetMonitor.vue'))
const SettingsDialog = defineAsyncComponent(() => import('./SettingsDialog.vue'))
const TmuxDialog = defineAsyncComponent(() => import('./TmuxDialog.vue'))
const KeyManagerDialog = defineAsyncComponent(() => import('./KeyManagerDialog.vue'))
const BatchExecDialog = defineAsyncComponent(() => import('./BatchExecDialog.vue'))
const ScenesDialog = defineAsyncComponent(() => import('./ScenesDialog.vue'))
const AlertsDialog = defineAsyncComponent(() => import('./AlertsDialog.vue'))
const toast = shallowRef('')
let timeout = 0
function notify(text: string) {
  toast.value = text
  window.clearTimeout(timeout)
  timeout = window.setTimeout(() => (toast.value = ''), 3000)
}
const { alertThresholds, unreadCount } = useAlerts()
const {
  flushDiskSave,
  hosts,
  groupNames,
  settings,
  snippets,
  commandHistory,
  recordCommand,
  clearCommandHistory,
  bookmarks,
  toggleBookmark,
  scenes,
  saveScene,
  deleteScene,
  lockPin,
  recent,
  connectionStats,
  used,
  clearRecent,
  save,
  lookup,
  remove,
  createGroup,
  renameGroup,
  deleteGroup,
  moveHostToGroup,
} = useLibrary(notify)
const {
  tabs,
  active,
  current,
  visible,
  activate,
  companion,
  vertical,
  gridSlots,
  isGrid,
  split,
  addToGrid,
  removeFromGrid,
  toggleGrid,
  reorder,
  moveStep,
  start,
  close,
  status,
  cycle,
} = useSessions()
const sidebar = useTemplateRef<InstanceType<typeof HostSidebar>>('sidebar')
const dockRef = useTemplateRef<InstanceType<typeof RemoteDock>>('dockRef')
const transferring = () => dockRef.value?.hasActiveTransfers() ?? false
let stopChecks: (() => void) | undefined
const tabMenu = useTemplateRef<InstanceType<typeof ContextMenu>>('tabMenu')
const tabsBar = useTemplateRef<HTMLDivElement>('tabsBar')
const panesRef = useTemplateRef<HTMLDivElement>('panes')
const compact = shallowRef(
  (() => {
    try {
      return localStorage.getItem('sidebarCompact') === '1'
    } catch {
      return false
    }
  })(),
)
watch(compact, (v) => {
  try {
    localStorage.setItem('sidebarCompact', v ? '1' : '0')
  } catch {}
})
const lockedScreen = shallowRef(false)
const draggingTabSlot = shallowRef('')
const dragOverTabSlot = shallowRef('')
const defaultSidebarWidth = 232
const minSidebarWidth = 176
const maxSidebarWidth = 380
const sidebarWidth = shallowRef(
  (() => {
    try {
      const n = Number(localStorage.getItem('sidebarWidth'))
      return Number.isFinite(n) && n >= minSidebarWidth && n <= maxSidebarWidth ? n : defaultSidebarWidth
    } catch {
      return defaultSidebarWidth
    }
  })(),
)
const draggingSidebar = shallowRef(false)
let sidebarDragStartX = 0
let sidebarDragStartW = defaultSidebarWidth
function clampSidebar(w: number) {
  return Math.round(Math.min(maxSidebarWidth, Math.max(minSidebarWidth, w)))
}
watch(sidebarWidth, (w) => {
  try {
    localStorage.setItem('sidebarWidth', String(w))
  } catch {}
})
function startSidebarResize(e: PointerEvent) {
  if (e.button !== 0) return
  const target = e.currentTarget as HTMLElement
  target.setPointerCapture(e.pointerId)
  sidebarDragStartX = e.clientX
  sidebarDragStartW = sidebarWidth.value
  draggingSidebar.value = true
  e.preventDefault()
}
function moveSidebarResize(e: PointerEvent) {
  if (!draggingSidebar.value) return
  sidebarWidth.value = clampSidebar(sidebarDragStartW + (e.clientX - sidebarDragStartX))
}
function stopSidebarResize(e: PointerEvent) {
  if (!draggingSidebar.value) return
  draggingSidebar.value = false
  const target = e.currentTarget as HTMLElement
  if (target.hasPointerCapture(e.pointerId)) target.releasePointerCapture(e.pointerId)
}
function stepSidebarResize(e: KeyboardEvent) {
  if (e.key === 'ArrowLeft') sidebarWidth.value = clampSidebar(sidebarWidth.value - 16)
  else if (e.key === 'ArrowRight') sidebarWidth.value = clampSidebar(sidebarWidth.value + 16)
  else if (e.key === 'Home') sidebarWidth.value = minSidebarWidth
  else if (e.key === 'End') sidebarWidth.value = maxSidebarWidth
  else if (e.key === 'Enter' || e.key === ' ') sidebarWidth.value = defaultSidebarWidth
  else return
  e.preventDefault()
  e.stopPropagation()
}
const panel = shallowRef<DockMode>(settings.autoOpenDock)
const lastPanel = shallowRef<Exclude<DockMode, ''>>(settings.autoOpenDock || 'files')
watch(panel, (v) => {
  if (v) lastPanel.value = v
})
const splitRatio = shallowRef(0.5)
const draggingSplit = shallowRef(false)
const broadcastTargets = ref<string[]>([])
const hoveredTab = shallowRef<{ tab: Tab & { slot: string }; x: number; y: number }>()
const maximized = shallowRef(false)

function startWindowDrag(e: MouseEvent) {
  if (!isTauri() || e.button !== 0 || e.detail > 1) return
  void invoke('win_start_drag').catch(() => {})
}
function minimizeWindow() {
  if (isTauri()) void invoke('win_minimize').catch(() => {})
}
async function toggleMaximizeWindow() {
  if (!isTauri()) return
  try {
    maximized.value = await invoke<boolean>('win_toggle_maximize')
  } catch {}
}
const choosingClose = shallowRef(false)
const rememberClose = shallowRef(false)
const runningCount = computed(() => tabs.value.filter(t => t.state !== 'ended').length)
let closing = false
function closeWindow() {
  if (!isTauri() || closing || choosingClose.value) return
  if (settings.closeAction === 'ask') {
    rememberClose.value = false
    choosingClose.value = true
  } else void finishClose(settings.closeAction)
}
async function finishClose(action: 'tray' | 'exit', chosen = false) {
  if (closing) return
  closing = true
  choosingClose.value = false
  try {
    if (action === 'tray') {
      await nextTick()
      await invoke('win_to_tray')
      if (chosen && rememberClose.value) settings.closeAction = 'tray'
      closing = false
      return
    }
    if (!chosen && settings.confirmClose && runningCount.value && !(await askConfirm({
      title: '确认退出 NovaShell',
      message: '当前仍有 ' + runningCount.value + ' 个正在运行的终端会话，退出窗口将断开所有连接与文件传输。',
      confirmText: '确认退出',
      danger: true,
    }))) {
      closing = false
      return
    }
    if (chosen && rememberClose.value) settings.closeAction = 'exit'
    await nextTick()
    await flushDiskSave()
    await invoke('win_close')
  } catch (error) {
    closing = false
    if (action === 'tray') settings.closeAction = 'ask'
    notify('操作失败，窗口已保留。' + String(error))
  }
}
async function syncMaximized() {
  if (!isTauri()) return
  try {
    maximized.value = await invoke<boolean>('win_is_maximized')
    document.getElementById('app')?.classList.toggle('maximized', maximized.value)
  } catch {}
}

const broadcasting = computed(
  () =>
    !!current.value &&
    broadcastTargets.value.length > 1 &&
    broadcastTargets.value.includes(current.value.slot),
)
const broadcastCount = computed(
  () => tabs.value.filter((t) => broadcastTargets.value.includes(t.slot) && t.state === 'ready').length,
)

const themeLabel = computed(() =>
  settings.themeMode === 'system'
    ? '跟随系统'
    : settings.themeMode === 'light'
      ? '浅色模式'
      : '深色模式',
)
function cycleTheme() {
  const order: ThemeMode[] = ['system', 'light', 'dark']
  const next = order[(order.indexOf(settings.themeMode) + 1) % order.length]
  settings.themeMode = next
  notify(`主题已切换为：${next === 'system' ? '跟随系统' : next === 'light' ? '浅色模式' : '深色模式'}`)
}

const firstVisible = computed(() =>
  !isGrid.value && companion.value ? (tabs.value.find((t) => visible(t))?.slot ?? '') : '',
)
function clampSplit(value: number) {
  return Math.min(0.8, Math.max(0.2, value))
}
function paneStyle(slot: string) {
  if (isGrid.value || !companion.value || slot !== firstVisible.value) return undefined
  return { flex: `0 0 calc(${(splitRatio.value * 100).toFixed(2)}% - 4px)` }
}
function updateSplitFromPointer(e: PointerEvent) {
  const rect = panesRef.value?.getBoundingClientRect()
  if (!rect || !rect.width || !rect.height) return
  const ratio = vertical.value
    ? (e.clientY - rect.top) / rect.height
    : (e.clientX - rect.left) / rect.width
  splitRatio.value = clampSplit(ratio)
}
function startSplitResize(e: PointerEvent) {
  if (e.button !== 0) return
  const target = e.currentTarget as HTMLElement
  target.setPointerCapture(e.pointerId)
  draggingSplit.value = true
  updateSplitFromPointer(e)
  e.preventDefault()
}
function moveSplitResize(e: PointerEvent) {
  if (draggingSplit.value) updateSplitFromPointer(e)
}
function stopSplitResize(e: PointerEvent) {
  if (!draggingSplit.value) return
  draggingSplit.value = false
  const target = e.currentTarget as HTMLElement
  if (target.hasPointerCapture(e.pointerId)) target.releasePointerCapture(e.pointerId)
}
function stepSplitResize(e: KeyboardEvent) {
  const dec = vertical.value ? 'ArrowUp' : 'ArrowLeft'
  const inc = vertical.value ? 'ArrowDown' : 'ArrowRight'
  if (e.key === dec) splitRatio.value = clampSplit(splitRatio.value - 0.05)
  else if (e.key === inc) splitRatio.value = clampSplit(splitRatio.value + 0.05)
  else if (e.key === 'Home') splitRatio.value = 0.2
  else if (e.key === 'End') splitRatio.value = 0.8
  else if (e.key === 'Enter' || e.key === ' ') splitRatio.value = 0.5
  else return
  e.preventDefault()
  e.stopPropagation()
}
watch(companion, (value) => {
  if (!value) splitRatio.value = 0.5
})
watch(
  tabs,
  (list) => {
    const valid = new Set(list.map((t) => t.slot))
    const next = broadcastTargets.value.filter((slot) => valid.has(slot))
    if (next.length !== broadcastTargets.value.length) broadcastTargets.value = next.length > 1 ? next : []
    if (hoveredTab.value && !valid.has(hoveredTab.value.tab.slot)) hoveredTab.value = undefined
    const timingKeys = Object.keys(lastCmdTimings.value)
    if (timingKeys.some((slot) => !valid.has(slot))) {
      const cleaned: Record<string, { command: string; durationMs: number }> = {}
      for (const slot of timingKeys) {
        if (valid.has(slot)) cleaned[slot] = lastCmdTimings.value[slot]
      }
      lastCmdTimings.value = cleaned
    }
    for (const slot of pendingTmuxReattach.keys()) {
      if (!valid.has(slot)) pendingTmuxReattach.delete(slot)
    }
    for (const slot of pendingInitialCwd.keys()) {
      if (!valid.has(slot)) pendingInitialCwd.delete(slot)
    }
  },
  { deep: false },
)

type Dialog =
  | 'create'
  | 'password'
  | 'settings'
  | 'transfer'
  | 'commands'
  | 'palette'
  | 'split'
  | 'broadcast'
  | 'tmux'
  | 'keys'
  | 'batch'
  | 'scenes'
  | 'alerts'
  | ''
const dialog = shallowRef<Dialog>('')
const lastCmdTimings = ref<Record<string, { command: string; durationMs: number }>>({})
const fleetOpen = shallowRef(false)
const activeTiming = computed(() => (active.value ? lastCmdTimings.value[active.value] : undefined))
const currentLayout = computed<SceneLayout>(() => {
  if (isGrid.value) return 'grid'
  if (companion.value) return vertical.value ? 'split-v' : 'split-h'
  return 'single'
})
function onCmdTiming(slot: string, info: { command: string; durationMs: number }) {
  lastCmdTimings.value = { ...lastCmdTimings.value, [slot]: info }
}
function handleSaveScene(name: string, hostKeys: string[], layout: SceneLayout) {
  const panes = tabs.value.filter(t => !t.local && hosts.value.some(h => key(h) === key(t)))
    .sort((a,b) => Number(b.slot === active.value) - Number(a.slot === active.value) ||
      Number(visible(b)) - Number(visible(a))).slice(0, hostKeys.length)
  const saved = saveScene(name, panes.map(key), layout, {
    directories: panes.map(t => t.native ? t.cwd || '' : ''),
    visibleCount: panes.filter(visible).length,
    ratio: splitRatio.value,
  })
  if (saved) notify('已保存场景「' + saved.name + '」，共 ' + panes.length + ' 个会话')
}
function restoreScene(scene: WorkspaceScene) {
  dismiss()
  const opened = new Set<string>()
  const panes: string[] = []
  for (const [index,k] of scene.hostKeys.slice(0,8).entries()) {
    const h = hosts.value.find(host => key(host) === k)
    if (!h) continue
    let tab = tabs.value.find(t => key(t) === k && t.state !== 'ended' && !opened.has(t.slot))
    if (!tab) {
      if (h.native && !vaulted(h)) continue
      const before = tabs.value.length
      connect(h)
      if (tabs.value.length <= before) continue
      tab = tabs.value[tabs.value.length - 1]
      const cwd = scene.directories?.[index]
      if (h.native && typeof cwd === 'string' && cwd.startsWith('/') && !/[\x00-\x1f\x7f]/.test(cwd))
        pendingInitialCwd.set(tab.slot,cwd)
    }
    opened.add(tab.slot)
    if (index < (scene.visibleCount ?? 4)) panes.push(tab.slot)
  }
  if (opened.size) {
    gridSlots.value = []
    companion.value = ''
    activate(panes[0] || [...opened][0])
    if (panes.length >= 2) {
      if (scene.layout === 'grid') gridSlots.value = panes.slice(0,4)
      else if (scene.layout === 'split-h' || scene.layout === 'split-v') {
        split(panes[1], scene.layout === 'split-v')
        if (typeof scene.ratio === 'number' && Number.isFinite(scene.ratio)) splitRatio.value = clampSplit(scene.ratio)
      }
    }
  }
  const skipped = scene.hostKeys.length - opened.size
  notify('已打开 ' + opened.size + ' 个会话' + (skipped ? '，跳过 ' + skipped + ' 个已删除或需手动登录的会话' : ''))
}
const splitOrigin = shallowRef('')
const splitGridMode = shallowRef(false)
const pendingTmuxReattach = new Map<string, string>()
const pendingInitialCwd = new Map<string, string>()
const seed = shallowRef(initial()),
  editing = shallowRef(false)
const pending = shallowRef<{
  host: Host
  save: boolean
  retry?: string
  password?: string
  mfaPrompt?: string
}>()
const activeRtt = shallowRef<number | null>(null)
const activeTunnelCount = shallowRef(0)
let statusTimer = 0
let statusBusy = false
let statusPingFailures = 0
async function refreshStatusMeta() {
  const t = current.value
  if (!isTauri() || !t || t.local || t.state !== 'ready') {
    activeRtt.value = null
    activeTunnelCount.value = 0
    return
  }
  if (document.hidden || statusBusy) return
  statusBusy = true
  try {
    if (t.native) {
      try {
        const ms = await invoke<number>('ssh_ping', { id: t.id })
        if (current.value?.id === t.id) {
          activeRtt.value = ms
          statusPingFailures = 0
        }
      } catch {
        if (current.value?.id === t.id) {
          activeRtt.value = null
          statusPingFailures += 1
          if (statusPingFailures >= 2) {
            statusPingFailures = 0
            void controls.get(t.slot)?.checkConnectionAlive()
          }
        }
      }
      try {
        const list = await invoke<TunnelStatus[]>('tunnel_list', { id: t.id })
        if (current.value?.id === t.id) activeTunnelCount.value = list.length
      } catch {}
    } else {
      try {
        const res = await invoke<ProbeResult[]>('probe_hosts', {
          targets: [{ key: key(t), host: t.host, port: t.port }],
        })
        if (current.value?.id === t.id) {
          activeRtt.value = res[0]?.online ? (res[0].latencyMs ?? null) : null
        }
      } catch {}
      activeTunnelCount.value = 0
    }
  } finally {
    statusBusy = false
  }
}
watch(
  () => [current.value?.id, current.value?.state],
  () => {
    window.clearInterval(statusTimer)
    activeRtt.value = null
    activeTunnelCount.value = 0
    statusPingFailures = 0
    if (current.value && !current.value.local && current.value.state === 'ready') {
      void refreshStatusMeta()
      statusTimer = window.setInterval(() => void refreshStatusMeta(), 12000)
    }
  },
  { immediate: true },
)
const controls = new Map<string, InstanceType<typeof TerminalPane>>()
function register(slot: string, pane: unknown) {
  if (pane) controls.set(slot, pane as InstanceType<typeof TerminalPane>)
  else controls.delete(slot)
}
const focus = () => controls.get(active.value)?.focus()
function dismiss() {
  dialog.value = ''
  splitOrigin.value = ''
  splitGridMode.value = false
  pending.value = undefined
  nextTick(focus)
}
function switchTab(slot: string) {
  dismiss()
  activate(slot)
}
function configure(h?: Host, edit = false) {
  seed.value = h ?? initial()
  editing.value = edit
  dialog.value = 'create'
}
function configureInGroup(group?: string) {
  configure(group ? { ...initial(), group } : initial(), false)
}
function cloneHost(h: Host) {
  configure({ ...h, name: (h.name || h.host) + ' 副本', saved: false }, false)
}
function connectInSplit(h: Host) {
  if (current.value) {
    vertical.value = false
    splitOrigin.value = active.value
  }
  connect(h)
}
function choose(d: Dialog | 'lock') {
  if (d === 'lock') {
    dismiss()
    lockedScreen.value = true
    return
  }
  if (d === 'create') configure()
  else dialog.value = d
}
function restoreEncryptedBundle(bundle: { hosts: Host[]; snippets?: Snippet[]; groups?: string[] }) {
  const existing = new Set(hosts.value.map(key))
  const addedHosts = bundle.hosts.filter((h) => !existing.has(key(h)))
  if (addedHosts.length) hosts.value = [...hosts.value, ...addedHosts]
  if (bundle.groups?.length) {
    for (const g of bundle.groups) createGroup(g)
  }
  if (bundle.snippets?.length) {
    const existingCmds = new Set(snippets.value.map((s) => s.name + '\0' + s.command))
    const merged = [
      ...snippets.value,
      ...bundle.snippets.filter(
        (s) => s && typeof s.name === 'string' && typeof s.command === 'string' && !existingCmds.has(s.name + '\0' + s.command),
      ),
    ]
    snippets.value = merged
  }
  notify(`已从加密包恢复 ${addedHosts.length} 台新主机与配置`)
}
function onTabDragStart(slot: string, e: DragEvent) {
  draggingTabSlot.value = slot
  hoveredTab.value = undefined
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('text/plain', slot)
  }
}
function onTabDrop(targetSlot: string) {
  if (draggingTabSlot.value && draggingTabSlot.value !== targetSlot) {
    reorder(draggingTabSlot.value, targetSlot)
  }
  draggingTabSlot.value = ''
  dragOverTabSlot.value = ''
}
function onTabKeydown(slot: string, e: KeyboardEvent) {
  if (e.altKey && e.shiftKey && e.code === 'ArrowLeft') {
    e.preventDefault()
    moveStep(slot, -1)
  } else if (e.altKey && e.shiftKey && e.code === 'ArrowRight') {
    e.preventDefault()
    moveStep(slot, 1)
  } else if (e.key === 'Delete') {
    void disconnect(slot)
  }
}
function onLongDone(slot: string, message: string) {
  const t = tabs.value.find((item) => item.slot === slot)
  if (t && active.value !== slot) t.unread = true
  notify(message)
  if (typeof Notification !== 'undefined') {
    if (Notification.permission === 'granted') {
      new Notification('NovaShell 命令完成', { body: message })
    } else if (Notification.permission === 'default') {
      void Notification.requestPermission().then((perm) => {
        if (perm === 'granted') new Notification('NovaShell 命令完成', { body: message })
      })
    }
  }
}
function runQuickBar(command: string, autoRun: boolean) {
  const ctrl = controls.get(active.value)
  if (!ctrl) return
  if (autoRun) ctrl.execute(command)
  else if (ctrl.insert(command)) ctrl.focus()
}
function runOnActiveTerminal(command: string) {
  controls.get(active.value)?.execute(command)
}
function saveForm(h: Host) {
  save(h, editing.value ? seed.value : undefined)
  dismiss()
  notify('主机已保存')
}
async function erase(h: Host) {
  if (await remove(h)) dismiss()
}
function login(h: Host, persist: boolean, retry?: string, password?: string, mfaPrompt?: string) {
  pending.value = { host: h, save: persist, retry, password, mfaPrompt }
  dialog.value = 'password'
}
function run(h: Host, secret?: Credentials, retry?: string) {
  const alongside = splitOrigin.value
  const intoGrid = splitGridMode.value
  dismiss()
  start(h, secret, retry)
  if (intoGrid) addToGrid(active.value)
  else if (alongside) split(alongside, vertical.value)
  used(h)
}
function connect(h: Host, persist = false, oneTimePassword?: string, retry?: string) {
  if (persist) save(h, editing.value ? seed.value : undefined)
  if (h.protocol === 'rdp') {
    dismiss()
    used(h)
    void invoke('rdp_launch', {
      host: h.host,
      port: h.port || 3389,
      user: h.user || null,
      fullscreen: !!h.rdpFullscreen,
    })
      .then(() => notify(`已启动 Windows 远程桌面 → ${h.host}:${h.port || 3389}`))
      .catch((e) => notify('启动 RDP 失败：' + String(e)))
    return
  }
  if (h.native && (!h.protocol || h.protocol === 'ssh') && !vaulted(h)) {
    login(h, persist || lookup(h) === h, retry, oneTimePassword)
  } else {
    run(h, undefined, retry)
  }
}
function authorize(secret?: Credentials) {
  const req = pending.value!
  const h = { ...req.host, saved: !secret }
  if (!secret) save(h)
  run(h, secret, req.retry)
}
function forgetHost(h: Host) {
  save({ ...h, saved: false })
  notify('已清除保存的密码')
}
function quick(h: Host, persist = false, oneTimePassword?: string) {
  if (persist) {
    connect(h, true, oneTimePassword)
    return
  }
  const existing = lookup(h)
  if (existing && !oneTimePassword) connect(existing)
  else connect(h, false, oneTimePassword)
}
function saveQuickHost(h: Host) {
  save(h)
  notify('主机已保存')
}
function retry(t: (typeof tabs.value)[number]) {
  const target = lookup(t) ?? t
  if (target.native && !vaulted(target)) login(target, !!lookup(t), t.slot)
  else run(target, undefined, t.slot)
}
function duplicateTab(t: (typeof tabs.value)[number]) {
  const inheritCwd = t.native && t.cwd ? t.cwd : ''
  const prevCount = tabs.value.length
  connect(lookup(t) ?? t)
  if (inheritCwd && tabs.value.length > prevCount) {
    const newest = tabs.value[tabs.value.length - 1]
    if (newest) pendingInitialCwd.set(newest.slot, inheritCwd)
  }
}
function saveSelectionAsSnippet(command: string) {
  const clean = command.trim().slice(0, 2000)
  if (!clean) return
  const name = clean.split(/\s+/).slice(0, 2).join(' ').slice(0, 32) || '终端片段'
  snippets.value = [{ name, command: clean, group: '摘录' }, ...snippets.value]
  notify(`已保存快捷命令「${name}」`)
}
function onNeedMfa(t: (typeof tabs.value)[number], prompt: string) {
  login(lookup(t) ?? t, false, t.slot, undefined, prompt || '请输入动态验证码 (OTP)')
}
async function disconnect(slot: string) {
  const t = tabs.value.find((item) => item.slot === slot)
  if (!t) return
  if (
    settings.confirmClose &&
    t.state !== 'ended' &&
    !(await askConfirm({
      title: '关闭终端会话',
      message: `确定关闭「${label(t)}」？正在运行的命令与文件传输将中止。`,
      confirmText: '关闭会话',
      danger: true,
    }))
  )
    return
  close(slot, false)
}
async function closeSlots(slots: string[], title: string) {
  if (!slots.length) return
  const running = tabs.value.filter((t) => slots.includes(t.slot) && t.state !== 'ended').length
  if (
    settings.confirmClose &&
    running > 0 &&
    !(await askConfirm({
      title,
      message: `将关闭 ${slots.length} 个标签页（其中 ${running} 个仍在运行），正在进行的传输将中止。`,
      confirmText: '确认关闭',
      danger: true,
    }))
  )
    return
  for (const slot of slots) close(slot, false)
}
function showTabTip(t: Tab & { slot: string }, event: MouseEvent) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  const x = Math.max(8, Math.min(rect.left, window.innerWidth - 280))
  hoveredTab.value = { tab: t, x, y: rect.bottom + 6 }
}
function openTabMenu(t: Tab & { slot: string }, event: MouseEvent) {
  hoveredTab.value = undefined
  const idx = tabs.value.findIndex((item) => item.slot === t.slot)
  const otherSlots = tabs.value.filter((item) => item.slot !== t.slot).map((item) => item.slot)
  const rightSlots = tabs.value.slice(idx + 1).map((item) => item.slot)
  const allSlots = tabs.value.map((item) => item.slot)
  const items: MenuItem[] = [
    { id: 'retry', label: '重新连接', icon: RotateCw, action: () => retry(t) },
    { id: 'dup', label: '复制当前会话', icon: CopyPlus, action: () => duplicateTab(t) },
    { id: 'sep-1', separator: true },
    {
      id: 'split-h',
      label: '左右分屏显示',
      icon: Columns2,
      disabled: tabs.value.length < 2 && t.slot === active.value,
      action: () => {
        if (t.slot !== active.value && current.value) split(t.slot, false)
        else toggleSplit(false)
      },
    },
    {
      id: 'split-v',
      label: '上下分屏显示',
      icon: Rows2,
      disabled: tabs.value.length < 2 && t.slot === active.value,
      action: () => {
        if (t.slot !== active.value && current.value) split(t.slot, true)
        else toggleSplit(true)
      },
    },
    { id: 'sep-2', separator: true },
    { id: 'close', label: '关闭当前标签', hint: '中键', icon: X, action: () => void disconnect(t.slot) },
    {
      id: 'close-others',
      label: '关闭其他标签',
      icon: XCircle,
      disabled: !otherSlots.length,
      action: () => void closeSlots(otherSlots, '关闭其他标签'),
    },
    {
      id: 'close-right',
      label: '关闭右侧标签',
      icon: XCircle,
      disabled: !rightSlots.length,
      action: () => void closeSlots(rightSlots, '关闭右侧标签'),
    },
    {
      id: 'close-all',
      label: '关闭所有标签',
      icon: XCircle,
      danger: true,
      action: () => void closeSlots(allSlots, '关闭所有标签'),
    },
  ]
  void tabMenu.value?.open(event.clientX, event.clientY, items, `标签 ${label(t)} 操作`)
}
function onTabsWheel(event: WheelEvent) {
  if (tabsBar.value && event.deltaY) {
    tabsBar.value.scrollLeft += event.deltaY
  }
}
const remote = computed(() => !!current.value?.native && current.value.state === 'ready')
function toggleDock(next?: Exclude<DockMode, ''>) {
  if (!next) {
    panel.value = panel.value ? '' : lastPanel.value
    return
  }
  panel.value = panel.value === next ? '' : next
}
function toggleSplit(stacked: boolean) {
  if (!current.value) return
  if (isGrid.value) {
    split(gridSlots.value.find((s) => s !== active.value) ?? '', stacked)
    return
  }
  if (companion.value) split(vertical.value === stacked ? '' : companion.value, stacked)
  else {
    vertical.value = stacked
    splitOrigin.value = active.value
    splitGridMode.value = false
    dialog.value = 'split'
  }
}
function handleGridSplit() {
  if (!current.value) return
  if (isGrid.value) {
    toggleGrid()
    return
  }
  if (tabs.value.length >= 2) {
    toggleGrid()
    if (gridSlots.value.length < 4) {
      notify(`已开启 ${gridSlots.value.length} 窗格视图，可继续点击「+」或分屏加入最多 4 个窗格`)
    }
  } else {
    splitOrigin.value = active.value
    splitGridMode.value = true
    dialog.value = 'split'
  }
}
function pair(slot: string) {
  if (splitGridMode.value) addToGrid(slot)
  else split(slot, vertical.value)
  dismiss()
}
function onPaneStatus(id: string, state: Tab['state']) {
  const prev = tabs.value.find((t) => t.id === id)?.state
  status(id, state)
  if (state === 'ended' && prev === 'ready' && alertThresholds.onDisconnect) {
    const tab = tabs.value.find((t) => t.id === id)
    if (tab && tab.native) {
      pushAlert('warning', label(tab), '连接', 'SSH 会话中断', `${endpoint(tab)} 连接已断开`, `disc:${tab.id}`)
    }
  }
  if (state === 'ready') {
    const tab = tabs.value.find((t) => t.id === id)
    if (!tab) return
    delete lastCmdTimings.value[tab.slot]
    const sessionName = pendingTmuxReattach.get(tab.slot)
    if (sessionName) {
      pendingTmuxReattach.delete(tab.slot)
      window.setTimeout(() => {
        if (!tabs.value.some(t => t.id === id && t.state === 'ready')) return
        controls.get(tab.slot)?.execute(`tmux attach-session -t ${shellQuote(sessionName)}`)
      }, 320)
    }
    const initCwd = pendingInitialCwd.get(tab.slot)
    if (initCwd) {
      pendingInitialCwd.delete(tab.slot)
      const target = initCwd === '~' ? '~' : shellQuote(initCwd)
      window.setTimeout(() => {
        if (tabs.value.some(t => t.id === id && t.state === 'ready')) controls.get(tab.slot)?.execute(`cd ${target}`)
      }, 260)
    }
  }
}
async function runTmux(command: string, sessionName: string) {
  const tab = current.value
  if (!tab) return
  dismiss()
  if (!(await controls.get(tab.slot)?.execute(command))) return
  tab.tmuxSession = sessionName
  notify(`已进入 tmux 会话：${sessionName}`)
}
function reattachTmux(tab: (typeof tabs.value)[number], sessionName: string) {
  pendingTmuxReattach.set(tab.slot, sessionName)
  retry(tab)
}
function openBroadcast() {
  dialog.value = 'broadcast'
}
function relayBroadcast(sourceSlot: string, data: string) {
  if (!broadcasting.value) return
  for (const slot of broadcastTargets.value) {
    if (slot === sourceSlot) continue
    controls.get(slot)?.sendBroadcast(data)
  }
}
function onCreateGroup(name: string) {
  if (createGroup(name)) notify(`已创建分组「${name}」`)
}
function onRenameGroup(oldName: string, nextName: string) {
  if (renameGroup(oldName, nextName)) notify(`分组已重命名为「${nextName}」`)
}
function onDeleteGroup(name: string) {
  deleteGroup(name)
  notify(`已删除分组「${name}」`)
}
function onMoveHost(h: Host, group: string) {
  moveHostToGroup(h, group)
  notify(`已将「${label(h)}」移至「${group}」`)
}
function onRenameHost(h: Host, name: string) {
  save({ ...h, name }, h)
  notify(name ? `已重命名为「${name}」` : '已恢复默认主机名')
}
async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    notify('已复制到剪贴板')
  } catch {
    notify('请允许访问系统剪贴板')
  }
}
function send(command: string, ids: string[]) {
  const attempted = tabs.value.filter((t) => ids.includes(t.id))
  const sent = attempted.filter((t) => controls.get(t.slot)?.insert(command))
  dismiss()
  if (sent.length === 1) activate(sent[0].slot)
  notify(`已填入 ${sent.length} 个终端，跳过 ${ids.length - sent.length} 个。未发送回车。`)
}
const shortcuts = APP_SHORTCUT_LEGEND
const { appMemoryMb, trimmingMemory, runMemoryTrim } = useMemoryGuard({ notify })

useAppShortcuts({
  isBlocked: () => !!dialog.value || lockedScreen.value,
  hasCurrentTab: () => !!current.value,
  hasRemoteTab: () => !!remote.value,
  getBinding: (id) => resolveShortcutBinding(settings.customShortcuts, id),
  cycleTab: (delta) => cycle(delta),
  activateTabIndex: (idx) => {
    if (!tabs.value[idx]) return false
    activate(tabs.value[idx].slot)
    return true
  },
  adjustFontSize: (action) => {
    if (action === 'inc') settings.fontSize = Math.min(26, settings.fontSize + 1)
    else if (action === 'dec') settings.fontSize = Math.max(11, settings.fontSize - 1)
    else settings.fontSize = 14
  },
  openPalette: () => choose('palette'),
  pastePlain: () => controls.get(active.value)?.pastePlain(),
  openCreate: () => configure(),
  focusSearch: () => {
    compact.value = false
    nextTick(() => sidebar.value?.focus())
  },
  toggleSidebar: () => {
    compact.value = !compact.value
  },
  lockScreen: () => {
    lockedScreen.value = true
  },
  toggleFind: () => controls.get(active.value)?.toggleFind(),
  splitH: () => toggleSplit(false),
  splitV: () => toggleSplit(true),
  splitGrid: () => handleGridSplit(),
  toggleSftp: () => toggleDock('files'),
  toggleMetrics: () => toggleDock('metrics'),
  reconnectCurrent: () => {
    if (current.value) retry(current.value)
  },
  closeCurrent: () => {
    if (current.value) void disconnect(current.value.slot)
  },
})
watch(
  active,
  (slot) => {
    const t = tabs.value.find((item) => item.slot === slot)
    if (t) t.unread = false
    document.querySelector('[aria-selected=true]')?.scrollIntoView({ inline: 'nearest', block: 'nearest' })
  },
  { flush: 'post' },
)
let boundsTimer = 0
function scheduleSaveBounds() {
  if (!isTauri()) return
  window.clearTimeout(boundsTimer)
  boundsTimer = window.setTimeout(async () => {
    try {
      const b = await invoke<[number, number, number, number, boolean] | null>('win_save_bounds')
      if (b) localStorage.setItem('winBounds', JSON.stringify(b))
    } catch {}
  }, 500)
}
function onWindowResize() {
  void syncMaximized()
  scheduleSaveBounds()
}
let heartbeatTimer = 0
let lastHeartbeatAt = Date.now()
function handleSystemWakeup() {
  if (!isTauri()) return
  let reconnectIdx = 0
  for (const t of tabs.value) {
    if (!t.native) continue
    const ctrl = controls.get(t.slot)
    if (!ctrl) continue
    if (t.state === 'ready') {
      void ctrl.checkConnectionAlive()
    } else if (t.state === 'ended' && settings.autoReconnect && vaulted(t)) {
      ctrl.triggerReconnect(300 + reconnectIdx * 350)
      reconnectIdx += 1
    }
  }
  if (!document.hidden) void refreshStatusMeta()
}
function checkHeartbeat() {
  const now = Date.now()
  const gap = now - lastHeartbeatAt
  lastHeartbeatAt = now
  if (gap > 25_000) {
    handleSystemWakeup()
  }
}
function onVisibilityChange() {
  if (!document.hidden) {
    checkHeartbeat()
    void refreshStatusMeta()
  }
}
let unlistenTrayExit: (() => void) | undefined
let unlistenClose: (() => void) | undefined
onMounted(() => {
  stopChecks = scheduleChecks()
  window.addEventListener('resize', onWindowResize)
  window.addEventListener('online', handleSystemWakeup)
  document.addEventListener('visibilitychange', onVisibilityChange)
  lastHeartbeatAt = Date.now()
  heartbeatTimer = window.setInterval(checkHeartbeat, 10_000)
  if (isTauri()) {
    void listen('tray-exit', () => { void finishClose('exit') })
      .then(fn => { unlistenTrayExit = fn })
      .catch(() => notify('托盘退出菜单不可用，请在偏好设置中选择退出程序'))
    void getCurrentWindow()
      .onCloseRequested((event) => {
        // Native and title-bar requests finish through the same Rust command.
        event.preventDefault()
        void closeWindow()
      })
      .then((fn) => {
        unlistenClose = fn
      })
      .catch(() => {})
    const revealWindow = async () => {
      let wantMaximized = false
      try {
        const raw = localStorage.getItem('winBounds')
        if (raw) {
          const [x, y, width, height, max] = JSON.parse(raw)
          wantMaximized = !!max
          if (typeof width === 'number' && typeof height === 'number') {
            await invoke('win_restore_bounds', { x, y, width, height, maximized: false }).catch(() => {})
          }
        }
      } catch {}
      await nextTick()
      // Wait for one browser paint commit (capped at 48ms in case rAF is throttled while hidden).
      await new Promise<void>((resolve) => {
        const t = window.setTimeout(resolve, 48)
        requestAnimationFrame(() => {
          window.clearTimeout(t)
          resolve()
        })
      })
      await invoke('win_ready', { maximized: wantMaximized }).catch(() => {})
      void syncMaximized()
      // Preload TerminalPane chunk right after first paint so opening the first connection never flashes blank.
      void import('./TerminalPane.vue')
    }
    void revealWindow()
  } else {
    void syncMaximized()
  }
})
onUnmounted(() => {
  stopChecks?.()
  unlistenTrayExit?.()
  unlistenClose?.()
  window.removeEventListener('resize', onWindowResize)
  window.removeEventListener('online', handleSystemWakeup)
  document.removeEventListener('visibilitychange', onVisibilityChange)
  window.clearTimeout(boundsTimer)
  window.clearInterval(statusTimer)
  window.clearInterval(heartbeatTimer)
  clearTimeout(timeout)
})
</script>
<template>
  <header class="titlebar row" :class="{ resizing: draggingSidebar }">
    <div
      class="brand-zone row"
      :class="{ aligned: !compact }"
      :style="!compact ? { width: sidebarWidth + 'px' } : undefined"
      @mousedown="startWindowDrag"
      @dblclick="toggleMaximizeWindow"
    >
      <div class="brand-id row">
        <img class="brand-logo" src="../icon.svg" alt="" width="20" height="20" />
        <span class="brand-name">Nova<b>Shell</b></span>
      </div>
      <button
        class="icon"
        title="切换主机栏 · Ctrl Shift B"
        aria-label="切换侧栏"
        @mousedown.stop
        @dblclick.stop
        @click="compact = !compact"
      >
        <PanelLeft />
      </button>
    </div>
    <div ref="tabsBar" class="tabs row" role="tablist" aria-label="工作区" @wheel.prevent="onTabsWheel">
      <button role="tab" :aria-selected="!current" @click="activate('')"><House />工作台</button>
      <button
        v-for="t in tabs"
        :key="t.slot"
        role="tab"
        draggable="true"
        :aria-selected="active === t.slot"
        :class="{
          'tab-dragging': draggingTabSlot === t.slot,
          'tab-dropover': dragOverTabSlot === t.slot && draggingTabSlot !== t.slot,
        }"
        :style="hostColor(t) ? { borderTop: `2px solid ${hostColor(t)}` } : undefined"
        @click="activate(t.slot)"
        @dragstart="onTabDragStart(t.slot, $event)"
        @dragover.prevent="draggingTabSlot && (dragOverTabSlot = t.slot)"
        @dragleave="dragOverTabSlot === t.slot && (dragOverTabSlot = '')"
        @drop.prevent="onTabDrop(t.slot)"
        @dragend="draggingTabSlot = ''; dragOverTabSlot = ''"
        @mouseenter="showTabTip(t, $event)"
        @mouseleave="hoveredTab = undefined"
        @contextmenu.prevent.stop="openTabMenu(t, $event)"
        @mousedown.middle.prevent
        @auxclick.middle="disconnect(t.slot)"
        @keydown="onTabKeydown(t.slot, $event)"
      >
        <i :class="t.unread ? 'unread' : t.state" /><span class="clip">{{ label(t) }}</span>
        <span class="close" title="关闭会话" @click.stop="disconnect(t.slot)"><X /></span>
      </button>
    </div>
    <button class="icon add-tab-btn" title="新建连接 · Ctrl Shift N" @click="configure()"><Plus /></button>
    <div class="drag-fill fill" @mousedown="startWindowDrag" @dblclick="toggleMaximizeWindow" />
    <div class="titlebar-actions row">
      <button class="palette" title="命令面板 · Ctrl Shift P" @click="choose('palette')">
        <Search /><span>命令面板</span><kbd>{{ current ? 'Ctrl ⇧ P' : 'Ctrl K' }}</kbd>
      </button>
      <button
        class="icon alert-trigger"
        :title="`告警中心${unreadCount ? `（${unreadCount} 条未读）` : ''}`"
        aria-label="告警中心"
        @click="choose('alerts')"
      >
        <Bell />
        <i v-if="unreadCount" class="alert-badge">{{ unreadCount > 99 ? '99+' : unreadCount }}</i>
      </button>
      <button
        class="icon"
        title="工作区场景快照（一键保存/恢复多标签与分屏布局）"
        aria-label="工作区场景"
        @click="choose('scenes')"
      >
        <Layers />
      </button>
      <button
        class="icon"
        title="锁定工作区 · Ctrl Shift L"
        aria-label="锁定工作区"
        @click="lockedScreen = true"
      >
        <Lock />
      </button>
      <button
        class="icon"
        :title="`切换主题（当前：${themeLabel}）`"
        :aria-label="`切换主题（当前：${themeLabel}）`"
        @click="cycleTheme"
      >
        <Monitor v-if="settings.themeMode === 'system'" />
        <Sun v-else-if="settings.themeMode === 'light'" />
        <Moon v-else />
      </button>
    </div>
    <div class="win-controls row">
      <button class="win-btn" title="最小化" aria-label="最小化" @click="minimizeWindow">
        <Minus />
      </button>
      <button
        class="win-btn"
        :title="maximized ? '向下还原' : '最大化'"
        :aria-label="maximized ? '向下还原' : '最大化'"
        @click="toggleMaximizeWindow"
      >
        <Copy v-if="maximized" class="win-restore" />
        <Square v-else class="win-max" />
      </button>
      <button class="win-btn win-close" title="关闭 NovaShell" aria-label="关闭窗口" @click="closeWindow">
        <X />
      </button>
    </div>
  </header>
  <div class="app-body" :class="{ resizing: draggingSidebar }">
    <div v-show="!compact" class="sidebar-wrap" :style="{ width: sidebarWidth + 'px' }">
      <HostSidebar
        ref="sidebar"
        :hosts="hosts"
        :group-names="groupNames"
        :tabs="tabs"
        :current="current"
        @create="configureInGroup"
        @connect="connect"
        @connect-split="connectInSplit"
        @edit="configure($event, true)"
        @rename-host="onRenameHost"
        @clone="cloneHost"
        @remove="erase"
        @star="save({ ...$event, favorite: !$event.favorite })"
        @settings="choose('settings')"
        @keys="choose('keys')"
        @batch="choose('batch')"
        @transfer="choose('transfer')"
        @create-group="onCreateGroup"
        @rename-group="onRenameGroup"
        @delete-group="onDeleteGroup"
        @move-host="onMoveHost"
      />
      <div
        role="separator"
        tabindex="0"
        class="sidebar-handle"
        :class="{ dragging: draggingSidebar }"
        aria-orientation="vertical"
        aria-label="调整左侧主机栏宽度"
        :aria-valuenow="sidebarWidth"
        :aria-valuemin="minSidebarWidth"
        :aria-valuemax="maxSidebarWidth"
        title="拖动调整左侧栏宽度，双击还原默认宽度"
        @pointerdown="startSidebarResize"
        @pointermove="moveSidebarResize"
        @pointerup="stopSidebarResize"
        @pointercancel="stopSidebarResize"
        @lostpointercapture="draggingSidebar = false"
        @dblclick="sidebarWidth = defaultSidebarWidth"
        @keydown="stepSidebarResize"
      />
    </div>
    <main>
    <div
      v-if="hoveredTab"
      class="tab-tip"
      role="tooltip"
      :style="{ left: hoveredTab.x + 'px', top: hoveredTab.y + 'px' }"
    >
      <div class="between tab-tip-head">
        <strong>{{ label(hoveredTab.tab) }}</strong>
        <span class="tab-tip-state">
          <i :class="hoveredTab.tab.state" />{{
            hoveredTab.tab.state === 'starting'
              ? '正在连接'
              : hoveredTab.tab.state === 'ended'
                ? '已结束'
                : '已连接'
          }}
        </span>
      </div>
      <code class="tab-tip-line">{{ endpoint(hoveredTab.tab) }}</code>
      <div class="tab-tip-meta">
        <span>{{ engine(hoveredTab.tab) }}</span>
        <span v-if="hoveredTab.tab.cwd" class="clip">目录: {{ hoveredTab.tab.cwd }}</span>
      </div>
      <small class="tab-tip-hint">中键关闭 · 右键更多操作</small>
    </div>
    <Dashboard
      v-show="!current"
      :active="!current"
      :hosts="hosts"
      :recent="recent"
      :snippets="snippets"
      :scenes="scenes"
      :stats="connectionStats"
      :sessions="tabs"
      @activate="switchTab"
      @commands="choose('commands')"
      @choose="choose"
      @restore-scene="restoreScene"
      @connect="quick"
      @save-host="saveQuickHost"
      @configure="configure"
      @copy="copy"
      @clear="clearRecent"
    />
    <div class="shell" v-show="current">
      <div class="toolbar row">
        <button title="终端日志 · 精简长行、筛选和横向滚动" @click="controls.get(active)?.openLogs()">
          <ScrollText /><span>日志</span>
        </button>
        <button class="icon" title="查找 · Ctrl Shift G" @click="controls.get(active)?.toggleFind()">
          <Search />
        </button>
        <button class="icon" title="复制所选 · Ctrl Shift C" @click="controls.get(active)?.copy()">
          <Copy />
        </button>
        <button
          class="icon"
          title="一键复制上次命令及输出"
          @click="controls.get(active)?.copyLastOutput()"
        >
          <ClipboardCheck />
        </button>
        <button
          class="icon"
          title="在当前行添加终端输出书签"
          @click="controls.get(active)?.addBookmark()"
        >
          <Bookmark />
        </button>
        <button
          class="icon"
          title="粘贴纯文本（去换行与格式）· Ctrl Shift Alt V"
          @click="controls.get(active)?.pastePlain()"
        >
          <ClipboardType />
        </button>
        <button
          class="icon"
          title="粘贴并保留原格式 · Ctrl Shift V"
          @click="controls.get(active)?.pasteRaw()"
        >
          <Clipboard />
        </button>
        <span class="tb-sep" aria-hidden="true" />
        <button class="icon" title="清除滚屏" @click="controls.get(active)?.clear()"><Eraser /></button>
        <button
          class="icon"
          title="导出滚屏文本，可能包含敏感信息"
          @click="controls.get(active)?.exportLog()"
        >
          <Download />
        </button>
        <span class="tb-sep" aria-hidden="true" />
        <button
          class="icon"
          title="左右分屏 · Ctrl Shift D"
          :aria-pressed="!isGrid && !!companion && !vertical"
          @click="toggleSplit(false)"
        >
          <Columns2 />
        </button>
        <button
          class="icon"
          title="上下分屏 · Ctrl Shift E"
          :aria-pressed="!isGrid && !!companion && vertical"
          @click="toggleSplit(true)"
        >
          <Rows2 />
        </button>
        <button
          class="icon"
          title="多窗格四分屏（最多 2×2）· Ctrl Shift 4"
          :aria-pressed="isGrid"
          @click="handleGridSplit"
        >
          <LayoutGrid />
        </button>
        <span class="tb-sep" aria-hidden="true" />
        <button
          class="icon"
          title="终端日志关键词自动高亮（ERROR/WARN/IP）"
          :aria-pressed="settings.keywordHighlight"
          @click="settings.keywordHighlight = !settings.keywordHighlight"
        >
          <Highlighter />
        </button>
        <div class="fill" />
        <button
          v-if="tabs.length > 1"
          :aria-pressed="broadcasting"
          title="多终端同步输入（自动跳过全屏程序）"
          @click="openBroadcast"
        >
          <Radio /><span>{{ broadcasting ? `同步中 (${broadcastCount})` : '同步输入' }}</span>
        </button>
        <button
          :aria-pressed="settings.showQuickBar"
          title="展开或收起底部快捷命令栏"
          @click="settings.showQuickBar = !settings.showQuickBar"
        >
          <PanelBottom /><span>命令栏</span>
        </button>
        <button @click="choose('commands')" title="快捷命令"><CodeXml /><span>快捷命令</span></button>
        <button
          v-if="current?.native"
          :disabled="!remote"
          :aria-pressed="!!current?.tmuxSession"
          title="远端 tmux 持久化会话探测与断线接管"
          @click="choose('tmux')"
        >
          <Layers /><span>{{ current?.tmuxSession ? `tmux: ${current.tmuxSession}` : 'tmux' }}</span>
        </button>
        <template v-if="current?.native">
          <button :disabled="!remote" title="上传文件到当前远端目录" @click="dockRef?.uploadToActive()">
            <Upload /><span>上传</span>
          </button>
          <button
            :disabled="!remote"
            :aria-pressed="!!panel"
            title="展开或收起右侧面板（SFTP / 监控 / 隧道 · Ctrl Shift S / M）"
            @click="toggleDock()"
          >
            <PanelRight /><span>{{ panel ? '收起面板' : '工具面板' }}</span>
          </button>
        </template>
      </div>
      <div v-if="broadcasting" class="broadcast-bar between" role="status">
        <span class="row"
          ><Radio :size="15" />多终端同步输入已开启，按键将同步发往 {{ broadcastCount }} 个就绪会话（自动跳过
          vim/top 等全屏程序）。</span
        >
        <button type="button" class="secondary" @click="broadcastTargets = []">停止同步</button>
      </div>
      <div class="work">
        <div
          ref="panes"
          class="panes"
          :class="{
            vertical: !isGrid && vertical,
            'grid-multi': isGrid,
            'grid-4': isGrid && gridSlots.length > 2,
            resizing: draggingSplit,
          }"
        >
          <template v-for="t in tabs" :key="t.slot">
            <TerminalPane
              :ref="(el) => register(t.slot, el)"
              v-show="visible(t)"
              :style="paneStyle(t.slot)"
              :tab="t"
              :active="active === t.slot"
              :settings="settings"
              :split="isGrid || !!companion"
              :broadcasting="broadcasting"
              :broadcast-hosts="broadcasting ? tabs.filter(x => broadcastTargets.includes(x.slot) && x.slot !== t.slot).map(endpoint) : undefined"
              :command-history="commandHistory"
              :snippets="snippets"
              @activate="activate(t.slot)"
              @unsplit="removeFromGrid(t.slot)"
              @retry="retry(t)"
              @reattach-tmux="reattachTmux(t, $event)"
              @status="onPaneStatus"
              @notify="notify"
              @directory="t.cwd = $event"
              @command="recordCommand"
              @files-changed="dockRef?.refreshFiles($event)"
              @broadcast="relayBroadcast(t.slot, $event)"
              @dock="toggleDock($event)"
              @upload="dockRef?.uploadToActive()"
              @split-pane="toggleSplit($event)"
              @duplicate="duplicateTab(t)"
              @open-remote-path="dockRef?.openRemotePath($event)"
              @long-done="onLongDone(t.slot, $event)"
              @save-snippet="saveSelectionAsSnippet"
              @need-mfa="onNeedMfa(t, $event)"
              @cmd-timing="onCmdTiming(t.slot, $event)"
            />
            <div
              v-if="!isGrid && companion && t.slot === firstVisible"
              role="separator"
              tabindex="0"
              class="split-handle"
              :class="{ dragging: draggingSplit }"
              :aria-orientation="vertical ? 'horizontal' : 'vertical'"
              :aria-label="vertical ? '调整上下分屏比例' : '调整左右分屏比例'"
              :aria-valuenow="Math.round(splitRatio * 100)"
              aria-valuemin="20"
              aria-valuemax="80"
              title="拖动调整分屏比例，双击还原均分"
              @pointerdown="startSplitResize"
              @pointermove="moveSplitResize"
              @pointerup="stopSplitResize"
              @pointercancel="stopSplitResize"
              @lostpointercapture="draggingSplit = false"
              @dblclick="splitRatio = 0.5"
              @keydown="stepSplitResize"
            />
          </template>
        </div>
        <RemoteDock
          ref="dockRef"
          v-model="panel"
          v-model:follow-terminal="settings.sftpFollowTerminal"
          :tabs="tabs"
          :current="current"
          :bookmarks="bookmarks"
          @toggle-bookmark="toggleBookmark"
          @notify="notify"
          @run-command="runOnActiveTerminal"
        />
      </div>
      <QuickBar
        v-if="settings.showQuickBar"
        :snippets="snippets"
        :ready="current?.state === 'ready'"
        @insert="runQuickBar"
        @manage="choose('commands')"
        @close="settings.showQuickBar = false"
      />
    </div>
    <footer role="status" class="row">
      <SquareTerminal /><span class="clip">{{ current ? endpoint(current) : '就绪' }}</span>
      <template v-if="current"
        ><i :class="current.state" />{{
          current.state === 'starting'
            ? '正在连接'
            : current.state === 'ended'
              ? '已结束'
              : current.native
                ? '已连接'
                : '终端运行中'
        }}</template
      >
      <div class="fill" />
      <button v-if="current?.native" class="status-pill" @click="fleetOpen = true">多机监控</button>
      <span
        v-if="current && activeTiming"
        class="status-pill timing-pill"
        :title="`上次命令：${activeTiming.command}`"
      >
        耗时 {{ formatDuration(activeTiming.durationMs) }}
      </span>
      <span
        v-if="settings.autoLog && current"
        class="status-pill rec"
        title="正在自动录制本会话终端日志"
        >REC</span
      >
      <button
        v-if="current?.native && activeTunnelCount > 0"
        type="button"
        class="status-pill tunnel-pill"
        title="点击查看活动 SSH 隧道"
        @click="toggleDock('tunnels')"
      >
        {{ activeTunnelCount }} 隧道
      </button>
      <span
        v-if="activeRtt !== null"
        class="status-pill rtt"
        :class="activeRtt < 50 ? 'fast' : activeRtt < 150 ? 'med' : 'slow'"
        title="当前主机 TCP 往返延迟"
      >
        {{ activeRtt }} ms
      </span>
      <button
        v-if="appMemoryMb !== null"
        type="button"
        class="status-pill"
        :disabled="trimmingMemory"
        title="NovaShell + WebView2 实时内存占用，点击立即释放空闲工作集与连接池"
        @click="runMemoryTrim(true)"
      >
        {{ appMemoryMb.toFixed(0) }} MB
      </button>
      <span>{{ current ? engine(current) : tabs.length + ' 个会话' }}</span><span class="encoding"
        >UTF-8</span
      >
    </footer>
  </main>
  </div>
  <ConnectionForm
    v-if="dialog === 'create'"
    :seed="seed"
    :hosts="hosts"
    :group-names="groupNames"
    :editing="editing"
    @close="dismiss"
    @save="saveForm"
    @connect="connect"
    @remove="erase"
    @forgot="forgetHost"
  />
  <PasswordDialog
    v-if="dialog === 'password' && pending"
    :target="pending.host"
    :allow-save="pending.save"
    :initial-password="pending.password"
    :mfa-prompt="pending.mfaPrompt"
    @close="dismiss"
    @done="authorize"
    @forget="forgetHost(pending.host); dismiss()"
  />
  <LibraryDialog
    v-if="dialog === 'transfer'"
    v-model="hosts"
    :snippets="snippets"
    :group-names="groupNames"
    @add-groups="(gs) => gs.forEach((g) => createGroup(g))"
    @restore-bundle="restoreEncryptedBundle"
    @close="dismiss"
    @notify="notify"
  />
  <AlertsDialog v-if="dialog === 'alerts'" @close="dismiss" />
  <Commands
    v-if="dialog === 'commands'"
    v-model="snippets"
    :tabs="tabs"
    :current="current"
    @close="dismiss"
    @copy="copy"
    @send="send"
  />
  <Palette
    v-if="dialog === 'palette'"
    :hosts="hosts"
    :tabs="tabs"
    @connect="connect"
    @switch="switchTab"
    @close="dismiss"
    @choose="choose"
  />
  <Modal v-if="dialog === 'broadcast'" title="多终端同步输入" @close="dismiss">
    <p>勾选需要同步接收键盘输入的会话（至少勾选 2 个）。处于 vim/top 等全屏程序的会话会自动跳过。</p>
    <div class="stack" style="margin-top: 12px">
      <label v-for="(t, i) in tabs" :key="t.slot" class="check">
        <input type="checkbox" v-model="broadcastTargets" :value="t.slot" />
        {{ i + 1 }} · {{ label(t) }} <small class="clip">{{ endpoint(t) }}</small>
      </label>
    </div>
    <div class="actions">
      <button type="button" @click="broadcastTargets = []">全部取消</button>
      <button type="button" class="primary" @click="dismiss">完成</button>
    </div>
  </Modal>
  <SettingsDialog
    v-if="dialog === 'settings'"
    :settings="settings"
    :shortcuts="shortcuts"
    :has-lock-pin="!!lockPin"
    @set-lock-pin="lockPin = $event"
    @clear-history="clearCommandHistory(); notify('已清空本地命令历史')"
    @close="dismiss"
  >
    <template #updates>
      <UpdatePanel :sessions="runningCount" :transferring="transferring" :save="flushDiskSave" />
    </template>
  </SettingsDialog>
  <Modal v-if="updates.prompt && !lockedScreen && !dialog && !choosingClose" title="软件更新" @close="updates.prompt = false">
    <UpdatePanel compact :sessions="runningCount" :transferring="transferring" :save="flushDiskSave" @close="updates.prompt = false" />
  </Modal>
  <KeyManagerDialog
    v-if="dialog === 'keys'"
    :current="current"
    @notify="notify"
    @close="dismiss"
  />
  <BatchExecDialog
    v-if="dialog === 'batch'"
    :hosts="hosts"
    :tabs="tabs"
    @notify="notify"
    @close="dismiss"
  />
  <FleetMonitor v-if="fleetOpen" :tabs="tabs" @select="fleetOpen = false; activate($event)" @close="fleetOpen = false" />
  <ScenesDialog
    v-if="dialog === 'scenes'"
    :scenes="scenes"
    :hosts="hosts"
    :tabs="tabs"
    :current-layout="currentLayout"
    @save="handleSaveScene"
    @restore="restoreScene"
    @remove="deleteScene"
    @close="dismiss"
  />
  <LockOverlay v-if="lockedScreen" :pin-hash="lockPin" @unlock="lockedScreen = false" />
  <TmuxDialog
    v-if="dialog === 'tmux' && current?.native"
    :id="current.id"
    :host-label="label(current)"
    @run="runTmux"
    @close="dismiss"
  />
  <Modal
    v-if="dialog === 'split'"
    :title="splitGridMode ? '加入四宫格分屏' : vertical ? '上下分屏' : '左右分屏'"
    @close="dismiss"
  >
    <p>选择并排显示的会话。再次按分屏按钮可合并视图。</p>
    <div class="split-list">
      <button v-for="t in tabs.filter((t) => t.slot !== active)" :key="t.slot" @click="pair(t.slot)">
        <Terminal />{{ label(t) }}<small class="clip">{{ endpoint(t) }}</small>
      </button>
      <button v-if="current && !current.local" @click="connect(lookup(current) ?? current)">
        <Copy />复制当前连接
      </button>
      <button @click="configure()"><Plus />新建连接</button>
      <button v-for="h in hosts" :key="key(h)" @click="connect(h)"><SquareTerminal />{{ label(h) }}</button>
    </div>
  </Modal>
  <ContextMenu ref="tabMenu" />
  <Modal v-if="choosingClose" class="close-choice" title="关闭 NovaShell" @close="choosingClose = false">
    <p>最小化到系统托盘后，SSH 连接和文件传输会继续运行。单击托盘图标可恢复窗口。</p>
    <p v-if="runningCount" class="exit-warning">退出程序将断开当前 {{ runningCount }} 个会话并中断传输。</p>
    <label class="remember-choice"><input type="checkbox" v-model="rememberClose" />记住我的选择</label>
    <small>可在「偏好设置 → 终端面板」中更改。</small>
    <div class="actions">
      <button class="secondary" @click="choosingClose = false">取消</button>
      <button class="secondary danger" @click="finishClose('exit', true)">退出程序</button>
      <button class="primary" autofocus @click="finishClose('tray', true)">最小化到系统托盘</button>
    </div>
  </Modal>
  <ConfirmDialog />
  <div v-if="toast" class="toast" role="status">{{ toast }}</div>
</template>
<style scoped>
.close-choice p { margin: 0 0 12px; line-height: 1.7; }
.exit-warning { color: var(--danger); }
.remember-choice { display: flex; align-items: center; gap: 7px; margin: 16px 0 5px; }
.close-choice small { color: var(--muted); }
.close-choice .actions { flex-wrap: wrap; }
main,
.shell,
.work,
.panes {
  display: flex;
  flex: 1;
  min-width: 0;
  min-height: 0;
}
main,
.shell,
.vertical {
  flex-direction: column;
}
.broadcast-bar {
  padding: 5px 12px;
  font-size: 12px;
  background: color-mix(in srgb, var(--accent) 16%, var(--side));
  border-bottom: 1px solid var(--accent);
  color: var(--ink);
  gap: 10px;
}
.broadcast-bar button {
  padding: 3px 10px;
  font-size: 12px;
}
.panes.resizing {
  user-select: none;
}
.panes.grid-multi {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  grid-auto-rows: minmax(0, 1fr);
  gap: 4px;
  background: var(--line);
}
.panes.grid-4 {
  grid-template-rows: repeat(2, minmax(0, 1fr));
}
.split-handle {
  position: relative;
  flex: 0 0 8px;
  cursor: col-resize;
  touch-action: pan-y;
  background: var(--page);
}
.split-handle::after {
  content: '';
  position: absolute;
  inset-block: 0;
  inset-inline-start: 3px;
  inline-size: 2px;
  background: var(--line);
  transition: background 0.14s;
}
.vertical > .split-handle {
  cursor: row-resize;
  touch-action: pan-x;
}
.vertical > .split-handle::after {
  inset-inline: 0;
  inset-block-start: 3px;
  inline-size: auto;
  block-size: 2px;
}
.split-handle:hover::after,
.split-handle:focus-visible::after,
.split-handle.dragging::after {
  background: var(--accent);
}
.split-handle:focus-visible {
  outline: 2px solid var(--blue);
  outline-offset: -2px;
}
main {
  container-type: inline-size;
}
.work {
  position: relative;
  container-type: inline-size;
}
.app-body {
  display: flex;
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}
.app-body.resizing,
.titlebar.resizing {
  user-select: none;
}
.sidebar-wrap {
  position: relative;
  flex: none;
  display: flex;
  min-height: 0;
}
.sidebar-handle {
  position: absolute;
  inset-block: 0;
  inset-inline-end: -4px;
  inline-size: 8px;
  cursor: col-resize;
  touch-action: pan-y;
  z-index: 8;
}
.sidebar-handle::after {
  content: '';
  position: absolute;
  inset-block: 0;
  inset-inline-start: 3px;
  inline-size: 2px;
  background: transparent;
  transition: background 0.14s;
}
.sidebar-handle:hover::after,
.sidebar-handle:focus-visible::after,
.sidebar-handle.dragging::after {
  background: var(--accent);
}
.sidebar-handle:focus-visible {
  outline: 2px solid var(--blue);
  outline-offset: -2px;
}
.titlebar {
  background: var(--side);
  height: 38px;
  flex: none;
  padding: 0;
  border-bottom: 1px solid var(--line);
  gap: 0;
}
.brand-zone {
  justify-content: space-between;
  gap: 8px;
  padding: 0 6px 0 12px;
  height: 100%;
  cursor: default;
  flex: none;
  border-right: 1px solid var(--line);
}
.brand-id {
  gap: 7px;
  min-width: 0;
}
.brand-logo {
  display: block;
  width: 20px;
  height: 20px;
  filter: drop-shadow(0 1px 4px #38bdf840);
}
.brand-name {
  font-size: 14px;
  font-weight: 700;
  letter-spacing: -0.3px;
  background: linear-gradient(110deg, var(--ink) 15%, var(--blue) 78%, #8b5cf6 100%);
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
}
.brand-name b {
  font-weight: 800;
}
.drag-fill {
  height: 100%;
  min-width: 28px;
}
.add-tab-btn {
  margin-left: 4px;
}
.titlebar-actions {
  gap: 4px;
  padding-right: 4px;
}
.win-controls {
  height: 100%;
  gap: 0;
  margin-left: 4px;
  flex: none;
}
.win-btn {
  width: 44px;
  height: 100%;
  padding: 0;
  border-radius: 0;
  color: var(--sub);
}
.win-btn svg {
  width: 14px;
  height: 14px;
}
.win-btn .win-max {
  width: 12px;
  height: 12px;
}
.win-btn .win-restore {
  width: 12px;
  height: 12px;
  transform: scaleX(-1);
}
.win-btn:hover:not(:disabled) {
  background: var(--hover);
  color: var(--ink);
}
.win-close:hover:not(:disabled) {
  background: #e81123;
  color: #fff;
}
.titlebar .icon,
.toolbar .icon {
  width: 28px;
  height: 28px;
}
.titlebar .icon svg,
.toolbar .icon svg {
  width: 15px;
  height: 15px;
}
.toolbar,
footer {
  background: var(--side);
  height: 38px;
  flex: none;
  padding: 0 8px;
  border-bottom: 1px solid var(--line);
  gap: 4px;
}
.tabs {
  height: 100%;
  overflow: auto;
  gap: 0;
  scrollbar-width: none;
}
.tabs button {
  border-radius: 0;
  height: 100%;
  padding-inline: 12px;
  border-right: 1px solid var(--line);
  color: var(--muted);
  font-size: 12.5px;
  flex: none;
  -webkit-user-select: none;
  user-select: none;
}
.tabs button.tab-dragging {
  opacity: 0.45;
}
.tabs button.tab-dropover {
  box-shadow: inset 3px 0 0 var(--accent);
}
i.unread {
  background: #f59e0b;
  box-shadow: 0 0 0 2px color-mix(in srgb, #f59e0b 35%, transparent);
}
.tabs button:first-child {
  border-left: none;
}
.tabs button[aria-selected='true'] {
  background: var(--page);
  color: var(--blue);
  box-shadow: inset 0 -2px var(--accent);
}
.tabs button:focus-visible {
  outline-offset: -3px;
}
.tabs span {
  max-width: 132px;
}
.close {
  border-radius: 4px;
  display: flex;
  padding: 2px;
}
.close svg {
  width: 13px;
  height: 13px;
}
.close:hover {
  background: var(--line);
  color: var(--danger);
}
.tab-tip {
  position: fixed;
  z-index: 40;
  width: 268px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: 0 12px 30px #0004;
  pointer-events: none;
  display: grid;
  gap: 5px;
}
.tab-tip-head {
  font-size: 12.5px;
}
.tab-tip-state {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
  color: var(--muted);
}
.tab-tip-line {
  font-size: 11.5px;
  color: var(--blue);
  overflow-wrap: anywhere;
}
.tab-tip-meta {
  display: flex;
  gap: 8px;
  font-size: 11px;
  color: var(--muted);
}
.tab-tip-hint {
  font-size: 10.5px;
  color: var(--muted);
  border-top: 1px solid var(--line);
  padding-top: 4px;
}
.palette {
  color: var(--muted);
  font-size: 12px;
  padding: 3px 8px;
}
.palette kbd {
  font-size: 10.5px;
}
.toolbar {
  height: 34px;
  gap: 2px;
  overflow-x: auto;
  scrollbar-width: none;
}
.toolbar button {
  font-size: 12px;
  color: var(--sub);
  padding: 4px 7px;
  gap: 5px;
}
.toolbar button svg {
  width: 15px;
  height: 15px;
}
.toolbar button[aria-pressed='true'] {
  color: var(--blue);
  background: var(--soft);
}
.tb-sep {
  width: 1px;
  height: 16px;
  background: var(--line);
  margin: 0 3px;
  flex: none;
}
.status-pill {
  padding: 1px 7px;
  border-radius: 999px;
  font: 10.5px var(--mono);
  background: var(--hover);
  color: var(--sub);
}
.status-pill.rec {
  background: color-mix(in srgb, var(--danger) 16%, transparent);
  color: var(--danger);
  font-weight: 700;
}
.status-pill.tunnel-pill {
  background: var(--soft);
  color: var(--blue);
  height: 18px;
}
.status-pill.rtt.fast {
  color: var(--green);
}
.status-pill.rtt.med {
  color: #d97706;
}
.status-pill.rtt.slow {
  color: var(--danger);
}
i {
  display: inline-block;
  flex: none;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--muted);
}
i.ready {
  background: var(--green);
}
i.starting {
  background: #ffbc58;
}
footer {
  height: 26px;
  border-top: 1px solid var(--line);
  border-bottom: none;
  color: var(--muted);
  font-size: 11.5px;
  padding: 0 12px;
  gap: 8px;
  white-space: nowrap;
}
footer svg {
  width: 14px;
  height: 14px;
  color: var(--blue);
}
.encoding {
  margin-left: 6px;
  padding-left: 10px;
  border-left: 1px solid var(--line);
}
.alert-trigger {
  position: relative;
}
.alert-badge {
  position: absolute;
  top: 2px;
  right: 2px;
  min-width: 15px;
  height: 15px;
  padding: 0 3px;
  border-radius: 99px;
  background: var(--danger);
  color: #fff;
  font: 700 9.5px/15px var(--mono);
  font-style: normal;
  text-align: center;
  pointer-events: none;
}
.split-list {
  display: grid;
  gap: 4px;
  margin-top: 12px;
}
.split-list button {
  justify-content: flex-start;
}
.split-list small {
  margin-left: auto;
}
.toast {
  position: fixed;
  top: 46px;
  right: 16px;
  padding: 8px 15px;
  border-radius: 9px;
  background: var(--card);
  color: var(--ink);
  border: 1px solid var(--line);
  box-shadow: 0 8px 26px #0003;
  z-index: 60;
  max-width: min(380px, 80vw);
  overflow-wrap: anywhere;
}
@container (max-width:780px) {
  .palette span,
  .palette kbd {
    display: none;
  }
}
@container (max-width: 920px) {
  .toolbar span { display: none; }
}
@container (max-width: 640px) {
  .toolbar { padding-inline: 4px; gap: 1px; height: auto; min-height: 34px; flex-wrap: wrap; }
  .toolbar button { width: 25px; height: 28px; padding: 4px; }
  .toolbar .tb-sep { margin-inline: 1px; }
}
</style>
