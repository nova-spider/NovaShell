<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import type { RemoteText } from './model'
import { shellQuote } from './safety'
import { askConfirm } from './useConfirm'
import {
  formatDuration,
  formatEta,
  formatShortTimestamp,
  useTransferHistory,
  type TransferRecord,
} from './useTransferHistory'
import Modal from './Modal.vue'
import ContextMenu, { type MenuItem } from './ContextMenu.vue'
import FileSearchResults, { type DeepSearchHit, type GrepSearchHit } from './FileSearchResults.vue'
const LogViewer = defineAsyncComponent(() => import('./LogViewer.vue'))
const SyncDeployDialog = defineAsyncComponent(() => import('./SyncDeployDialog.vue'))
import {
  Archive,
  ArrowDownWideNarrow,
  ArrowRight,
  ArrowUp,
  ArrowUpNarrowWide,
  Check,
  CheckSquare,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Copy,
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FilePlus2,
  FileDiff,
  FileText,
  Fingerprint,
  Folder,
  FolderDown,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  FolderSearch,
  FolderUp,
  HardDrive,
  History,
  House,
  Image as ImageIcon,
  Link2,
  ListChecks,
  LocateFixed,
  Pencil,
  RefreshCw,
  RotateCw,
  ScrollText,
  Search,
  Shield,
  Square,
  Star,
  Terminal,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'

interface Entry {
  name: string
  dir: boolean
  symlink: boolean
  size: number
  mtime: number
  permissions: string
}
interface Directory {
  path: string
  entries: Entry[]
}
interface Progress {
  done: number
  total: number
  currentFile?: string
  filesDone?: number
  filesTotal?: number
}
interface TransferOutcome {
  name: string
  localPath?: string | null
  size: number
  files: number
}
interface PendingTransfer {
  webAssets?: boolean
  batch: boolean
  scanning: boolean
  overwrite: boolean
  name: string
  files: number
  completed: number
  key: string
  remote: string
  local: string
  upload: boolean
  source: { size: number }
  target?: { size: number }
}
type TransferKind = 'upload' | 'upload-paths' | 'download' | 'download-dir'
interface TransferTask {
  webAssets?: boolean
  taskId: string
  kind: TransferKind
  label: string
  targetDir: string
  name?: string
  paths?: string[]
  resumeKey?: string
  overwrite?: boolean
  status: 'running' | 'done' | 'failed' | 'cancelled' | 'paused'
  done: number
  total: number
  speedBps: number
  startedAt: number
  currentFile?: string
  filesDone?: number
  filesTotal?: number
  summary?: string
  error?: string
  cancelling?: boolean
}

// Each terminal owns a keyed panel. Hiding the panel keeps its transfer alive.
const { id, hostKey, hostLabel, diffBaseName, active, cwd, saved, bookmarks } = defineProps<{
  id: string
  hostKey?: string
  hostLabel?: string
  diffBaseName?: string
  bookmarks?: string[]
  active: boolean
  cwd?: string
  saved?: RemoteText
}>()
const follow = defineModel<boolean>('follow', { default: true })
const emit = defineEmits<{
  editText: [file: RemoteText]
  previewImage: [file: RemoteText]
  setDiffBase: [file: RemoteText & { hostLabel: string }]
  compareDiff: [file: RemoteText & { hostLabel: string }]
  clearDiffBase: []
  notify: [text: string]
  runCommand: [command: string]
  toggleBookmark: [dir: string]
}>()
function isImageFile(name: string) {
  return /\.(?:png|jpe?g|webp|gif|svg|bmp|ico)$/i.test(name)
}
const pendingFollow = shallowRef('')
const lastSyncedCwd = shallowRef('')
const directory = shallowRef<Directory>()
const pathInput = shallowRef('.')
const editingPath = shallowRef(false)
const pathInputRef = useTemplateRef<HTMLInputElement>('pathInputRef')
const crumbsRef = useTemplateRef<HTMLDivElement>('crumbsRef')
async function startEditPath() {
  if (locked.value) return
  editingPath.value = true
  await nextTick()
  pathInputRef.value?.focus()
  pathInputRef.value?.select()
}
function commitPath() {
  editingPath.value = false
  void goTo(pathInput.value)
}
function cancelEditPath() {
  if (!editingPath.value) return
  pathInput.value = path.value
  editingPath.value = false
}
const query = shallowRef('')
const deepSearching = shallowRef(false)
const deepHits = shallowRef<DeepSearchHit[] | null>(null)
const grepSearching = shallowRef(false)
const grepHits = shallowRef<GrepSearchHit[] | null>(null)
const syncDialogDir = shallowRef('')
const selectMode = shallowRef(false)
const selectedNames = ref<string[]>([])
const dragHover = shallowRef<string>()
const showHidden = shallowRef(true)
const sortBy = shallowRef<'name' | 'mtime' | 'size'>('name')
const sortDesc = shallowRef(false)
const listing = shallowRef(false)
const saving = shallowRef(false)
const error = shallowRef('')
const edit = shallowRef<{ original?: string }>()
const chmodTarget = shallowRef<{ name: string; octal: string }>()
const draft = shallowRef('')
const nameInput = useTemplateRef<HTMLInputElement>('nameInput')
const chmodInput = useTemplateRef<HTMLInputElement>('chmodInput')
const list = useTemplateRef<HTMLDivElement>('list')
const logFile = shallowRef<RemoteText>()
const ctxMenu = useTemplateRef<InstanceType<typeof ContextMenu>>('ctxMenu')
const page = shallowRef(0)
const pageSize = 60
const path = computed(() => directory.value?.path ?? '.')
const locked = computed(() => listing.value || saving.value || !!edit.value || !!chmodTarget.value)
const pathChanged = computed(() => pathInput.value !== path.value)
const breadcrumbs = computed(() => {
  const current = path.value
  if (!current.startsWith('/')) return []
  const parts = current.split('/').filter(Boolean)
  const items = [{ label: '/', target: '/' }]
  let acc = ''
  for (const part of parts) {
    acc += '/' + part
    items.push({ label: part, target: acc })
  }
  return items
})
const filtered = computed(() => {
  const entries = directory.value?.entries ?? []
  const key = query.value.toLowerCase()
  const list = entries.filter((item) => {
    if (!showHidden.value && item.name.startsWith('.')) return false
    if (key && !item.name.toLowerCase().includes(key)) return false
    return true
  })
  const dir = sortDesc.value ? -1 : 1
  return [...list].sort((a, b) => {
    if (a.dir !== b.dir) return b.dir ? 1 : -1
    if (sortBy.value === 'mtime') return (a.mtime - b.mtime) * dir || a.name.localeCompare(b.name)
    if (sortBy.value === 'size') return (a.size - b.size) * dir || a.name.localeCompare(b.name)
    return a.name.localeCompare(b.name) * dir
  })
})
function changeSort(field: 'name' | 'mtime' | 'size') {
  if (sortBy.value === field) sortDesc.value = !sortDesc.value
  else {
    sortBy.value = field
    sortDesc.value = field !== 'name'
  }
  showPage(0)
}
function cdTerminalTo(targetPath: string) {
  emit('runCommand', `cd ${shellQuote(targetPath)}`)
  emit('notify', `终端已切换至 ${targetPath}`)
}
function tailRemoteFile(fullPath: string) {
  emit('runCommand', `tail -n 100 -f ${shellQuote(fullPath)}`)
}
function extractArchive(name: string, fullPath: string) {
  const lower = name.toLowerCase()
  const q = shellQuote(fullPath)
  const dirQ = shellQuote(path.value)
  if (lower.endsWith('.tar.gz') || lower.endsWith('.tgz')) emit('runCommand', `tar -xzvf ${q} -C ${dirQ}`)
  else if (lower.endsWith('.tar.xz')) emit('runCommand', `tar -xJvf ${q} -C ${dirQ}`)
  else if (lower.endsWith('.tar')) emit('runCommand', `tar -xvf ${q} -C ${dirQ}`)
  else if (lower.endsWith('.zip')) emit('runCommand', `unzip -o ${q} -d ${dirQ}`)
}
function checksumFile(fullPath: string) {
  emit('runCommand', `sha256sum ${shellQuote(fullPath)}`)
}
function diskUsageDir(fullPath: string) {
  emit('runCommand', `du -sh ${shellQuote(fullPath)}`)
}
function toggleSelect(name: string) {
  const idx = selectedNames.value.indexOf(name)
  if (idx >= 0) selectedNames.value.splice(idx, 1)
  else selectedNames.value.push(name)
}
function toggleSelectMode() {
  selectMode.value = !selectMode.value
  if (!selectMode.value) selectedNames.value = []
}
async function deleteSelected() {
  const names = [...selectedNames.value]
  if (!names.length || unavailable.value) return
  if (
    !(await askConfirm({
      title: `批量删除 ${names.length} 项`,
      message: `确定永久删除选中的 ${names.length} 个远端文件/目录吗？删除后无法恢复。`,
      confirmText: `删除 ${names.length} 项`,
      danger: true,
    }))
  ) {
    return
  }
  saving.value = true
  error.value = ''
  let okCount = 0
  let firstError: unknown = null
  const entriesByName = new Map((directory.value?.entries ?? []).map((e) => [e.name, e]))
  try {
    let cursor = 0
    const workerCount = Math.min(4, names.length)
    await Promise.all(
      Array.from({ length: workerCount }, async () => {
        while (cursor < names.length && !firstError) {
          const name = names[cursor++]
          const entry = entriesByName.get(name)
          const isDir = !!(entry?.dir && !entry?.symlink)
          try {
            await invoke('sftp_delete', { id, path: path.value, name, dir: isDir })
            okCount++
          } catch (cause) {
            if (!firstError) firstError = cause
          }
        }
      }),
    )
    if (firstError) {
      error.value = `已删除 ${okCount}/${names.length} 项，后续失败：${String(firstError)}`
    }
  } finally {
    saving.value = false
    selectedNames.value = []
    selectMode.value = false
  }
  if (okCount) {
    result.value = `已批量删除 ${okCount} 项`
    await open()
  }
}
async function openExternalEditor(name: string) {
  if (unavailable.value) return
  error.value = ''
  try {
    await invoke<string>('sftp_edit_external', { id, path: path.value, name })
    result.value = `已用本机程序打开 ${name}，保存后将自动回传`
    emit('notify', `已用本机编辑器打开 ${name}（Ctrl+S 保存自动回传）`)
  } catch (e) {
    error.value = String(e)
  }
}
const pages = computed(() => Math.max(1, Math.ceil(filtered.value.length / pageSize)))
const isBookmarked = computed(() => (bookmarks ?? []).includes(path.value))
function shortMtime(mtime: number) {
  if (!mtime) return ''
  const d = new Date(mtime * 1000)
  const mm = String(d.getMonth() + 1).padStart(2, '0')
  const dd = String(d.getDate()).padStart(2, '0')
  const hh = String(d.getHours()).padStart(2, '0')
  const mi = String(d.getMinutes()).padStart(2, '0')
  return `${mm}-${dd} ${hh}:${mi}`
}
async function runDeepFind() {
  const q = query.value.trim()
  if (!q || deepSearching.value || unavailable.value) return
  deepSearching.value = true
  grepHits.value = null
  error.value = ''
  try {
    deepHits.value = await invoke<DeepSearchHit[]>('sftp_find', { id, path: path.value, query: q })
  } catch (e) {
    error.value = String(e)
  } finally {
    deepSearching.value = false
  }
}
async function runGrepFind() {
  const q = query.value.trim()
  if (!q || grepSearching.value || unavailable.value) return
  grepSearching.value = true
  deepHits.value = null
  error.value = ''
  try {
    grepHits.value = await invoke<GrepSearchHit[]>('sftp_grep', { id, path: path.value, query: q })
  } catch (e) {
    error.value = String(e)
  } finally {
    grepSearching.value = false
  }
}
function openGrepHit(hit: GrepSearchHit) {
  grepHits.value = null
  void open(hit.dir)
  emit('editText', { id, path: hit.dir, name: hit.name, line: hit.line })
}
function onSyncDone(msg: string) {
  syncDialogDir.value = ''
  result.value = msg
  emit('notify', msg)
  void open()
}
function openDeepHit(hit: { path: string; dir: string; name: string; isDir: boolean }) {
  deepHits.value = null
  if (hit.isDir) {
    void open(hit.path)
  } else {
    void open(hit.dir)
    emit('editText', { id, path: hit.dir, name: hit.name })
  }
}
const visible = computed(() =>
  filtered.value
    .slice(page.value * pageSize, (page.value + 1) * pageSize)
    .map((item) => ({
      ...item,
      details: details(item),
      formattedSize: bytes(item.size),
      shortTime: shortMtime(item.mtime),
    })),
)
let disposed = false

function bytes(n: number) {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB']
  let i = 0
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024
    i++
  }
  return `${n.toFixed(i && n < 10 ? 1 : 0)} ${units[i]}`
}

function details(item: Entry) {
  const modified = item.mtime ? new Date(item.mtime * 1000).toLocaleString('zh-CN') : ''
  return [item.name, item.permissions, modified].filter(Boolean).join('\n')
}

function showPage(index: number) {
  page.value = index
  if (list.value) list.value.scrollTop = 0
}

function child(name: string) {
  return (path.value === '/' ? '' : path.value) + '/' + name
}

function goTo(input: string) {
  if (!input) return
  if (input === '~') return open('.')
  if (input.startsWith('~/')) return open('./' + input.slice(2))
  return open(input.startsWith('/') ? input : child(input))
}

async function open(target = path.value) {
  if (locked.value || disposed) return
  listing.value = true
  error.value = ''
  try {
    const result = await invoke<Directory>('sftp_list', { id, path: target })
    if (disposed) return
    if (result.path !== path.value) {
      query.value = ''
      deepHits.value = null
      grepHits.value = null
      selectedNames.value = []
      showPage(0)
    } else if (selectedNames.value.length) {
      const validSet = new Set(result.entries.map((e) => e.name))
      selectedNames.value = selectedNames.value.filter((n) => validSet.has(n))
    }
    directory.value = result
    pathInput.value = result.path
    if (page.value >= pages.value) showPage(pages.value - 1)
  } catch (cause) {
    pathInput.value = path.value
    error.value = `无法打开 ${target}。${String(cause)}`
  } finally {
    listing.value = false
  }
}

async function startEdit(original?: string) {
  if (locked.value || pathChanged.value) return
  error.value = ''
  edit.value = { original }
  draft.value = original ?? ''
  await nextTick()
  nameInput.value?.select()
}

function stopEdit() {
  if (saving.value) return
  edit.value = undefined
  error.value = ''
}

async function saveName() {
  if (!edit.value || saving.value) return
  const original = edit.value.original
  const name = draft.value
  if (name === original) return stopEdit()
  if (!name.trim() || name === '.' || name === '..' || name.includes('/')) {
    error.value = '请输入单个名称，不能使用 .、.. 或包含 / 的路径。'
    return
  }
  saving.value = true
  error.value = ''
  try {
    const base = { id, path: path.value }
    if (original) await invoke('sftp_rename', { ...base, name: original, newName: name })
    else await invoke('sftp_mkdir', { ...base, name })
    edit.value = undefined
    query.value = ''
  } catch (cause) {
    error.value = String(cause)
    return
  } finally {
    saving.value = false
  }
  await open()
  reveal(name)
}

async function startChmod(item: Entry) {
  if (locked.value || pathChanged.value) return
  error.value = ''
  chmodTarget.value = { name: item.name, octal: item.dir ? '755' : '644' }
  await nextTick()
  chmodInput.value?.select()
}

async function applyChmod() {
  if (!chmodTarget.value || saving.value) return
  const raw = chmodTarget.value.octal.trim()
  if (!/^[0-7]{3,4}$/.test(raw)) {
    error.value = '请输入 3 或 4 位八进制权限值，例如 755 或 0644。'
    return
  }
  saving.value = true
  error.value = ''
  const name = chmodTarget.value.name
  try {
    await invoke('sftp_chmod', { id, path: path.value, name, mode: parseInt(raw, 8) })
    chmodTarget.value = undefined
    result.value = `已修改权限 ${name} → ${raw}`
  } catch (cause) {
    error.value = String(cause)
    return
  } finally {
    saving.value = false
  }
  await open()
}

async function removeEntry(item: Entry) {
  if (unavailable.value) return
  const kind = item.dir && !item.symlink ? '目录及其所有内容' : '文件'
  if (
    !(await askConfirm({
      title: `删除远端${item.dir && !item.symlink ? '目录' : '文件'}`,
      message: `确定永久删除远端${kind}「${item.name}」？此操作不可恢复。`,
      confirmText: '确认删除',
      danger: true,
    }))
  )
    return
  saving.value = true
  error.value = ''
  try {
    await invoke('sftp_delete', { id, path: path.value, name: item.name, dir: item.dir && !item.symlink })
    result.value = `已删除 ${item.name}`
  } catch (cause) {
    error.value = String(cause)
    return
  } finally {
    saving.value = false
  }
  await open()
}

async function copyPath(target: string) {
  try {
    await navigator.clipboard.writeText(target)
    result.value = `已复制路径 ${target}`
    emit('notify', `已复制路径 ${target}`)
  } catch {
    error.value = '无法访问系统剪贴板'
  }
}

function reveal(name: string) {
  const index = filtered.value.findIndex((item) => item.name === name)
  if (index < 0) return
  showPage(Math.floor(index / pageSize))
  nextTick(() => list.value?.children[index % pageSize]?.scrollIntoView({ block: 'nearest' }))
}

const { transferHistory, addTransferRecord, removeTransferRecord, clearTransferHistory } = useTransferHistory()
const queueTab = shallowRef<'active' | 'downloads' | 'uploads'>('active')
const historyOnlyHost = shallowRef(false)

const filteredHistory = computed(() => {
  const list = transferHistory.value
  if (!historyOnlyHost.value || !hostKey) return list
  return list.filter((r) => r.hostKey === hostKey)
})
const downloadHistory = computed(() => filteredHistory.value.filter((r) => r.direction === 'download'))
const uploadHistory = computed(() => filteredHistory.value.filter((r) => r.direction === 'upload'))

async function revealLocal(localPath?: string) {
  if (!localPath) return
  try {
    await invoke('reveal_in_explorer', { path: localPath })
  } catch (cause) {
    error.value = String(cause)
  }
}

function normalizeOutcome(raw: TransferOutcome | string | null | undefined, fallbackName: string): TransferOutcome | null {
  if (raw === null || raw === undefined) return null
  if (typeof raw === 'string') return { name: raw, size: 0, files: 1 }
  return {
    name: raw.name || fallbackName,
    localPath: raw.localPath ?? undefined,
    size: Number(raw.size) || 0,
    files: Number(raw.files) || 1,
  }
}

function useTransferQueue() {
  const tasks = ref<TransferTask[]>([])
  const queueOpen = shallowRef(false)
  const result = shallowRef('')

  const activeTasks = computed(() => tasks.value.filter((t) => t.status === 'running'))
  const finishedCount = computed(() => tasks.value.filter((t) => t.status !== 'running').length)

  const pendingJobs = shallowRef<PendingTransfer[]>([])
  const busyJob = shallowRef('')
  let scan = 0
  async function scanPending() {
    if (!active || disposed) return
    const generation = ++scan
    try {
      const list = await invoke<PendingTransfer[]>('sftp_pending',{id})
      if (generation === scan && !disposed) pendingJobs.value = list
    } catch (e) {
      if (!disposed && active) error.value = String(e)
    }
  }
  watch([() => active, queueOpen, () => activeTasks.value.length], scanPending, {immediate: true})

  async function handlePending(job: PendingTransfer, discard = false) {
    if (busyJob.value) return
    const direction = job.upload ? '上传' : '下载'
    const detail = [
      job.scanning ? job.name + ' · 重新扫描选定项目' : job.batch ? job.name + ' · 已完成 ' + job.completed + '/' + job.files + ' 个文件' : job.name,
      ...(job.webAssets ? ['修复站点读取权限 · 资源文件 0644，目录允许其他用户读取和进入'] : []),
      (job.batch && job.upload ? '首项 ' : '本机 ') + job.local, '远端 ' + job.remote,
    ].join('\n')
    if (!(await askConfirm({
      title: discard ? '放弃续传' : '继续' + direction,
      message: discard ? '删除临时文件和任务记录，保留已完成的文件和目录。' :
        (job.target || job.overwrite ? '续传完成后将替换同名目标文件。' : '核对文件并从已传位置继续。') + '请确认本机与远端路径。',
      detail, danger: discard || job.overwrite || !!job.target, confirmText: discard ? '放弃续传' : '确认继续',
    })) || disposed || !active) return
    busyJob.value = job.key
    error.value = ''
    try {
      if (discard) await invoke('sftp_discard',{id,key:job.key})
      else {
        const dir = job.batch ? job.remote : job.remote.slice(0, job.remote.lastIndexOf('/')) || '/'
        await start(job.upload ? undefined : job.name, dir, !!job.target, job)
      }
    } catch (e) { error.value = String(e) }
    finally { busyJob.value = ''; await scanPending() }
  }

  function createTask(spec: Omit<TransferTask, 'taskId' | 'status' | 'done' | 'total' | 'speedBps' | 'startedAt'>) {
    const task: TransferTask = {
      ...spec,
      taskId: crypto.randomUUID(),
      status: 'running',
      done: 0,
      total: 0,
      speedBps: 0,
      startedAt: Date.now(),
    }
    tasks.value = [task, ...tasks.value].slice(0, 12)
    queueOpen.value = true
    queueTab.value = 'active'
    return task
  }

  function updateTask(taskId: string, patch: Partial<TransferTask>) {
    const idx = tasks.value.findIndex((t) => t.taskId === taskId)
    if (idx < 0) return
    tasks.value[idx] = { ...tasks.value[idx], ...patch }
  }

  function removeTask(taskId: string) {
    tasks.value = tasks.value.filter((t) => t.taskId !== taskId)
  }

  function clearFinished() {
    tasks.value = tasks.value.filter((t) => t.status === 'running')
  }

  function makeChannel(taskId: string) {
    const progress = new Channel<Progress>()
    let lastTime = performance.now()
    let lastDone: number | undefined
    let smoothedSpeed = 0
    progress.onmessage = (value) => {
      if (disposed) return
      const now = performance.now()
      const dt = (now - lastTime) / 1000
      let speedBps: number | undefined
      if (lastDone === undefined) lastDone = value.done
      if (dt >= 0.15 && value.done >= lastDone) {
        const instant = (value.done - lastDone) / dt
        smoothedSpeed = smoothedSpeed > 0 ? smoothedSpeed * 0.65 + instant * 0.35 : instant
        speedBps = smoothedSpeed
        lastTime = now
        lastDone = value.done
      }
      const cur = tasks.value.find((t) => t.taskId === taskId)
      const dynamicLabel =
        value.currentFile && cur && (cur.kind === 'upload' || cur.kind === 'upload-paths')
          ? `上传 ${value.currentFile}`
          : undefined
      updateTask(taskId, {
        done: value.done,
        total: value.total,
        currentFile: value.currentFile,
        filesDone: value.filesDone,
        filesTotal: value.filesTotal,
        ...(dynamicLabel ? { label: dynamicLabel } : {}),
        ...(speedBps !== undefined ? { speedBps } : {}),
      })
    }
    return progress
  }

  async function start(name?: string, targetDir?: string, overwrite = false, resume?: PendingTransfer) {
    if (!resume && (locked.value || !directory.value || pathChanged.value)) return
    const target = targetDir ?? path.value
    if (!resume && !name) return chooseUpload(false, target, overwrite)
    const isDownload = !!name
    const task = createTask({
      kind: isDownload ? 'download' : 'upload',
      resumeKey: resume?.key,
      label: resume ? '继续' + (resume.upload ? '上传 ' : '下载 ') + resume.name : isDownload ? `下载 ${name}` : `选择上传文件 → ${target}`,
      targetDir: target,
      name,
      overwrite,
    })
    error.value = ''
    let uploaded: string | undefined
    try {
      const raw = await invoke<TransferOutcome | string | null>(resume ? 'sftp_resume' : 'sftp_download', {
        key: resume?.key,
        id,
        path: target,
        name,
        overwrite,
        taskId: task.taskId,
        progress: makeChannel(task.taskId),
      })
      const outcome = normalizeOutcome(raw, name || '文件')
      if (!outcome || disposed) {
        removeTask(task.taskId)
        return
      }
      const durationMs = Date.now() - task.startedAt
      const sizePart = outcome.size ? ` (${bytes(outcome.size)} · ${formatDuration(durationMs)})` : ''
      const msg = `已${isDownload ? '下载' : '上传'} ${outcome.name}${sizePart}`
      updateTask(task.taskId, {
        label: `${isDownload ? '下载' : '上传'} ${outcome.name}`,
        status: 'done',
        done: outcome.size || task.total,
        total: outcome.size || task.total,
        summary: msg,
        speedBps: 0,
      })
      addTransferRecord({
        direction: isDownload ? 'download' : 'upload',
        hostKey: hostKey || id,
        name: outcome.name,
        remotePath: resume?.remote ?? (isDownload ? (target === '/' ? '/' + name : target + '/' + name) : target),
        localPath: outcome.localPath ?? undefined,
        size: outcome.size,
        files: outcome.files,
        status: 'done',
        durationMs,
      })
      result.value = msg
      emit('notify', msg)
      if (!isDownload) uploaded = outcome.name
    } catch (cause) {
      const msg = String(cause)
      const durationMs = Date.now() - task.startedAt
      if (msg === '传输已取消') {
        updateTask(task.taskId, { status: 'paused', summary: '已暂停', speedBps: 0 })
        addTransferRecord({
          direction: isDownload ? 'download' : 'upload',
          hostKey: hostKey || id,
          name: task.currentFile || name || target,
          remotePath: target,
          size: task.done,
          files: 1,
          status: 'cancelled',
          durationMs,
        })
        result.value = '已暂停，可在传输中心继续'
      } else {
        const friendly =
          !isDownload && !overwrite && msg.includes('目标已存在')
            ? '远端已存在同名文件，可右键选择「上传并覆盖同名」或先重命名。'
            : msg
        updateTask(task.taskId, { status: 'failed', error: friendly, speedBps: 0 })
        addTransferRecord({
          direction: isDownload ? 'download' : 'upload',
          hostKey: hostKey || id,
          name: task.currentFile || name || target,
          remotePath: target,
          size: task.done,
          files: 1,
          status: 'failed',
          error: friendly,
          durationMs,
        })
        error.value = friendly
      }
    }
    if (uploaded && path.value === target && !listing.value && !pathChanged.value) {
      await open()
      reveal(uploaded)
    }
  }

  async function downloadDir(name: string, names?: string[], savedTarget?: string) {
    if (locked.value || !directory.value || pathChanged.value) return
    const target = savedTarget ?? path.value
    const task = createTask({
      kind: 'download-dir',
      paths: names,
      label: names ? "下载所选 " + names.length + " 项" : `下载目录 ${name}`,
      targetDir: target,
      name,
    })
    error.value = ''
    try {
      const raw = await invoke<TransferOutcome | string | null>('sftp_download_dir', {
        id,
        path: target,
        names,
        name,
        taskId: task.taskId,
        progress: makeChannel(task.taskId),
      })
      const outcome = normalizeOutcome(raw, name)
      if (!outcome || disposed) {
        removeTask(task.taskId)
        return
      }
      const durationMs = Date.now() - task.startedAt
      const msg = `已下载 ${outcome.name} (${bytes(outcome.size)} · ${formatDuration(durationMs)})`
      updateTask(task.taskId, {
        status: 'done',
        done: outcome.size || task.total,
        total: outcome.size || task.total,
        summary: msg,
        speedBps: 0,
      })
      addTransferRecord({
        direction: 'download',
        hostKey: hostKey || id,
        name: outcome.name,
        remotePath: names ? target : target === '/' ? '/' + name : target + '/' + name,
        localPath: outcome.localPath ?? undefined,
        size: outcome.size,
        files: outcome.files,
        status: 'done',
        durationMs,
      })
      result.value = msg
      emit('notify', msg)
    } catch (cause) {
      const msg = String(cause)
      const durationMs = Date.now() - task.startedAt
      if (msg === '传输已取消') {
        updateTask(task.taskId, { status: 'paused', summary: '已暂停', speedBps: 0 })
      } else {
        updateTask(task.taskId, { status: 'failed', error: msg, speedBps: 0 })
        addTransferRecord({
          direction: 'download',
          hostKey: hostKey || id,
          name,
          remotePath: target,
          size: task.done,
          files: 0,
          status: 'failed',
          error: msg,
          durationMs,
        })
        error.value = msg
      }
    }
  }

  async function uploadPaths(paths: string[], overwrite = false, target = path.value, webAssets = false) {
    if (!paths.length || locked.value || !directory.value) return
    const task = createTask({
      kind: 'upload-paths',
      label: `上传 ${paths.length} 项 → ${target}`,
      targetDir: target,
      paths,
      webAssets,
      overwrite,
    })
    error.value = ''
    let uploaded: string | undefined
    let retryOverwrite = false
    try {
      const raw = await invoke<TransferOutcome | string>('sftp_upload_paths', {
        id,
        path: target,
        paths,
        webAssets,
        overwrite,
        taskId: task.taskId,
        progress: makeChannel(task.taskId),
      })
      const outcome = normalizeOutcome(raw, `${paths.length} 项`)
      if (!outcome || disposed) return
      const durationMs = Date.now() - task.startedAt
      const msg = `已上传 ${outcome.name} (${bytes(outcome.size)} · ${formatDuration(durationMs)})`
      updateTask(task.taskId, {
        label: `上传 ${outcome.name}`,
        status: 'done',
        done: outcome.size || task.total,
        total: outcome.size || task.total,
        summary: msg,
        speedBps: 0,
      })
      addTransferRecord({
        direction: 'upload',
        hostKey: hostKey || id,
        name: outcome.name,
        remotePath: target,
        localPath: outcome.localPath ?? undefined,
        size: outcome.size,
        files: outcome.files,
        status: 'done',
        durationMs,
      })
      result.value = msg
      emit('notify', msg)
      uploaded = outcome.name
    } catch (cause) {
      const msg = String(cause)
      const durationMs = Date.now() - task.startedAt
      if (msg === '传输已取消') {
        updateTask(task.taskId, { status: 'paused', summary: '已暂停', speedBps: 0 })
        result.value = '已暂停，可在传输中心继续'
      } else if (!overwrite && msg.includes('目标已存在')) {
        removeTask(task.taskId)
        if (msg.startsWith('目标已存在：') && paths.length === 1 && /(?:^|[\\/])(?:dist|build|out)[\\/]?$/i.test(paths[0])) {
          repairRead.value = false
          folderChoice.value = { target, origin: path.value, paths }
          return
        }
        retryOverwrite = await askConfirm({
          title: '覆盖同名文件',
          message: '远端目录已存在同名文件，是否覆盖上传？',
          confirmText: '覆盖上传',
          danger: true,
        })
        if (!retryOverwrite) error.value = msg
      } else {
        updateTask(task.taskId, { status: 'failed', error: msg, speedBps: 0 })
        addTransferRecord({
          direction: 'upload',
          hostKey: hostKey || id,
          name: task.label,
          remotePath: target,
          size: task.done,
          files: 0,
          status: 'failed',
          error: msg,
          durationMs,
        })
        error.value = msg
      }
    }
    if (retryOverwrite) {
      await uploadPaths(paths, true, target, webAssets)
      return
    }
    if (uploaded && path.value === target && !listing.value) {
      await open()
    }
  }

  async function cancelTask(taskId: string) {
    updateTask(taskId, { cancelling: true })
    try {
      await invoke('sftp_cancel', { id, taskId })
    } catch (cause) {
      updateTask(taskId, { cancelling: false })
      error.value = String(cause)
    }
  }

  async function retryTask(task: TransferTask) {
    removeTask(task.taskId)
    if (task.kind === 'upload-paths' && task.paths?.length) {
      await uploadPaths(task.paths, task.overwrite, task.targetDir, task.webAssets)
    } else if (task.kind === 'download-dir' && task.name) {
      await downloadDir(task.name, task.paths, task.targetDir)
    } else {
      await start(task.name, task.targetDir, task.overwrite)
    }
  }

  return {
    tasks,
    activeTasks,
    finishedCount,
    queueOpen, pendingJobs, busyJob, handlePending,
    result,
    start,
    downloadDir,
    uploadPaths,
    cancelTask,
    retryTask,
    clearFinished,
  }
}
const {
  tasks,
  activeTasks,
  finishedCount,
  queueOpen, pendingJobs, busyJob, handlePending,
  result,
  start,
  downloadDir,
  uploadPaths,
  cancelTask,
  retryTask,
  clearFinished,
} = useTransferQueue()
const unavailable = computed(() => locked.value || !directory.value || pathChanged.value)
const folderChoice = shallowRef<{ target: string; origin: string; paths: string[] }>()
const repairRead = ref(false)
async function chooseUpload(folder: boolean, target = path.value, overwrite = false) {
  const origin = path.value
  try {
    const paths = await invoke<string[]>('sftp_pick_upload', { folder })
    if (!paths.length || disposed) return
    if (!active || unavailable.value || path.value !== origin)
      return emit('notify', '上传目录已改变，请重新选择')
    await uploadPaths(paths, overwrite, target)
  } catch (cause) {
    error.value = String(cause)
  }
}
function submitFolder() {
  const choice = folderChoice.value
  folderChoice.value = undefined
  if (!choice || disposed || !active || unavailable.value || path.value !== choice.origin)
    return emit('notify', '上传目录已改变，请重新选择')
  void uploadPaths(choice.paths, true, choice.target, repairRead.value)
}
function taskPercentNum(t: TransferTask): number {
  if (t.status === 'done') return 100
  if (!t.total) return 0
  return Math.min(100, Math.floor((t.done * 100) / t.total))
}
function taskPercent(t: TransferTask) {
  if (!t.total) return t.status === 'done' ? '100%' : '准备中'
  return `${taskPercentNum(t)}%`
}
function redownloadHistory(rec: TransferRecord) {
  if (rec.remotePath.includes('/')) {
    const idx = rec.remotePath.lastIndexOf('/')
    const dir = rec.remotePath.slice(0, idx) || '/'
    const fileName = rec.remotePath.slice(idx + 1)
    if (fileName) {
      void start(fileName, dir, false)
      return
    }
  }
  void open(rec.remotePath)
}
async function openUploadRemote(rec: TransferRecord) {
  if (!rec.remotePath) return
  if (path.value !== rec.remotePath) {
    await open(rec.remotePath)
  } else {
    await open()
  }
  reveal(rec.name)
  emit('notify', `已定位到远端目录 ${rec.remotePath}`)
}
function toggleTransferDrawer(prefer?: 'active' | 'downloads' | 'uploads') {
  if (prefer && (!queueOpen.value || queueTab.value !== prefer)) {
    queueTab.value = prefer
    queueOpen.value = true
  } else {
    queueOpen.value = !queueOpen.value
  }
}
function editText(name = '') {
  if (!unavailable.value) emit('editText', { id, path: path.value, name })
}

function openItemMenu(event: MouseEvent, item: Entry) {
  const fullPath = child(item.name)
  const isArchive = /\.(?:tar\.gz|tgz|tar\.xz|tar|zip)$/i.test(item.name)
  const items: MenuItem[] = [
    ...(item.dir || item.symlink
      ? [
          {
            id: 'open',
            label: '打开目录',
            icon: FolderOpen,
            disabled: locked.value,
            action: () => void open(fullPath),
          },
          {
            id: 'cd-here',
            label: '终端 cd 到此目录',
            icon: Terminal,
            action: () => cdTerminalTo(fullPath),
          },
          {
            id: 'upload-dir',
            label: '上传文件到此目录',
            icon: Upload,
            disabled: unavailable.value,
            action: () => void start(undefined, fullPath, false),
          },
          {
            id: 'upload-folder-into',
            label: '递归上传文件夹到此目录',
            icon: FolderUp,
            disabled: unavailable.value,
            action: () => chooseUpload(true, fullPath),
          },
          {
            id: 'sync-deploy',
            label: '增量同步 / 部署预览与回滚',
            icon: FolderGit2,
            disabled: unavailable.value,
            action: () => { syncDialogDir.value = fullPath },
          },
          ...(item.dir && !item.symlink
            ? [
                {
                  id: 'download-dir',
                  label: '递归下载整个目录',
                  icon: FolderDown,
                  disabled: unavailable.value,
                  action: () => void downloadDir(item.name),
                },
                {
                  id: 'du-dir',
                  label: '统计目录占用大小 (du -sh)',
                  icon: HardDrive,
                  action: () => diskUsageDir(fullPath),
                },
              ]
            : []),
        ]
      : [
          ...(isImageFile(item.name)
            ? [
                {
                  id: 'preview-image',
                  label: '直接预览图片',
                  icon: ImageIcon,
                  disabled: unavailable.value,
                  action: () => emit('previewImage', { id, path: path.value, name: item.name }),
                },
              ]
            : [
                {
                  id: 'edit',
                  label: '内置编辑器查看 / 编辑',
                  icon: FileText,
                  disabled: unavailable.value,
                  action: () => editText(item.name),
                },
                {
                  id: 'edit-external',
                  label: '本机编辑器打开（保存自动回传）',
                  icon: ExternalLink,
                  disabled: unavailable.value,
                  action: () => void openExternalEditor(item.name),
                },
                {
                  id: 'diff-base',
                  label: '设为对比基准 (Diff)',
                  icon: FileDiff,
                  disabled: unavailable.value,
                  action: () =>
                    emit('setDiffBase', {
                      id,
                      path: path.value,
                      name: item.name,
                      hostLabel: hostLabel || hostKey || '当前主机',
                    }),
                },
                ...(diffBaseName
                  ? [
                      {
                        id: 'diff-compare',
                        label: `与「${diffBaseName}」对比差异`,
                        icon: FileDiff,
                        disabled: unavailable.value,
                        action: () =>
                          emit('compareDiff', {
                            id,
                            path: path.value,
                            name: item.name,
                            hostLabel: hostLabel || hostKey || '当前主机',
                          }),
                      },
                    ]
                  : []),
              ]),
          {
            id: 'log-viewer',
            label: '实时日志查看器',
            icon: ScrollText,
            disabled: unavailable.value,
            action: () => { logFile.value = { id, path: path.value, name: item.name } },
          },
          {
            id: 'tail-f',
            label: '在终端 tail -f 实时追踪',
            icon: ScrollText,
            action: () => tailRemoteFile(fullPath),
          },
          {
            id: 'sha256',
            label: '计算 SHA256 校验和',
            icon: Fingerprint,
            action: () => checksumFile(fullPath),
          },
          ...(isArchive
            ? [
                {
                  id: 'extract',
                  label: '在终端解压到当前目录',
                  icon: Archive,
                  action: () => extractArchive(item.name, fullPath),
                },
              ]
            : []),
          {
            id: 'download',
            label: '下载到本地',
            icon: Download,
            disabled: unavailable.value,
            action: () => void start(item.name),
          },
        ]),
    { id: 'sep-1', separator: true },
    {
      id: 'rename',
      label: '重命名',
      hint: 'F2',
      icon: Pencil,
      disabled: unavailable.value,
      action: () => void startEdit(item.name),
    },
    {
      id: 'chmod',
      label: '修改权限 (chmod)',
      icon: Shield,
      disabled: unavailable.value,
      action: () => void startChmod(item),
    },
    {
      id: 'copy-path',
      label: '复制完整路径',
      icon: Copy,
      action: () => void copyPath(fullPath),
    },
    { id: 'sep-2', separator: true },
    {
      id: 'delete',
      label: item.dir && !item.symlink ? '删除目录' : '删除文件',
      icon: Trash2,
      danger: true,
      disabled: unavailable.value,
      action: () => void removeEntry(item),
    },
  ]
  void ctxMenu.value?.open(event.clientX, event.clientY, items, `${item.name} 操作菜单`)
}

function openBlankMenu(event: MouseEvent) {
  const items: MenuItem[] = [
    {
      id: 'upload',
      label: '上传文件到当前目录',
      icon: Upload,
      disabled: unavailable.value,
      action: () => void start(undefined, undefined, false),
    },
    {
      id: 'upload-overwrite',
      label: '上传并覆盖同名文件',
      icon: Upload,
      disabled: unavailable.value,
      action: () => void start(undefined, undefined, true),
    },
    {
      id: 'upload-folder',
      label: '递归上传文件夹',
      icon: FolderUp,
      disabled: unavailable.value,
      action: () => chooseUpload(true),
    },
    { id: 'sep-1', separator: true },
    {
      id: 'new-file',
      label: '新建文本文件',
      icon: FilePlus2,
      disabled: unavailable.value,
      action: () => editText(),
    },
    {
      id: 'new-dir',
      label: '新建目录',
      icon: FolderPlus,
      disabled: unavailable.value,
      action: () => void startEdit(),
    },
    { id: 'sep-2', separator: true },
    {
      id: 'refresh',
      label: '刷新目录',
      icon: RefreshCw,
      disabled: locked.value,
      action: () => void open(),
    },
    {
      id: 'cd-current',
      label: '让终端 cd 到当前目录',
      icon: Terminal,
      action: () => cdTerminalTo(path.value),
    },
    {
      id: 'copy-dir',
      label: '复制当前目录路径',
      icon: Copy,
      action: () => void copyPath(path.value),
    },
  ]
  void ctxMenu.value?.open(event.clientX, event.clientY, items, 'SFTP 目录操作菜单')
}

watch(
  () => saved,
  async (file) => {
    if (file?.id !== id || file.path !== path.value) return
    query.value = ''
    result.value = '已保存 ' + file.name
    await open()
    reveal(file.name)
  },
)
function normalizeFollowTarget(target: string) {
  if (target === '~') return '.'
  if (target.startsWith('~/')) return './' + target.slice(2)
  return target
}
async function syncToTerminal(force = false) {
  if (!cwd) {
    if (force) emit('notify', '暂未检测到远端终端目录，请在终端内切换一次目录')
    return
  }
  const normalized = normalizeFollowTarget(cwd)
  if (!force && normalized === path.value) {
    lastSyncedCwd.value = cwd
    return
  }
  if (unavailable.value) {
    pendingFollow.value = cwd
    return
  }
  pendingFollow.value = ''
  lastSyncedCwd.value = cwd
  await goTo(cwd)
}
async function refreshDirectory() {
  if (follow.value && cwd && cwd !== lastSyncedCwd.value) {
    await syncToTerminal(true)
  } else {
    await open()
  }
}
watch(
  [follow, () => active, () => cwd],
  ([enabled, visible, target], [, , oldTarget], cleanup) => {
    if (!enabled || !target) return
    const changed = target !== oldTarget || target !== lastSyncedCwd.value
    if (!visible) {
      if (changed) pendingFollow.value = target
      return
    }
    if (!changed && !pendingFollow.value) return
    const timer = window.setTimeout(() => {
      void syncToTerminal(false)
    }, 180)
    cleanup(() => window.clearTimeout(timer))
  },
  { immediate: true },
)
watch(unavailable, (busy) => {
  if (!busy && follow.value && active && pendingFollow.value) {
    const next = pendingFollow.value
    pendingFollow.value = ''
    if (next === cwd) void syncToTerminal(false)
  }
})

// Coalesce changes while a panel is hidden, navigating or editing a path.
const dirty = shallowRef(false)
watch([dirty, () => active, unavailable], ([pending, visible, busy]) => {
  if (!pending || !visible || busy || disposed) return
  dirty.value = false
  void open()
})
watch(path, () => {
  void nextTick(() => {
    if (crumbsRef.value) crumbsRef.value.scrollLeft = crumbsRef.value.scrollWidth
  })
})
onMounted(() => open())
onBeforeUnmount(() => {
  disposed = true
})
defineExpose({
  invalidate: () => { dirty.value = true },
  triggerUpload: () => void start(undefined, undefined, false),
  hoverDrop: (over: boolean) => { dragHover.value = over ? path.value : undefined },
  receiveDrop(paths: string[]) {
    if (!active || locked.value || !directory.value || pathChanged.value || (dragHover.value && dragHover.value !== path.value))
      return emit('notify', '目录未就绪或已改变，请确认目标后重新拖入')
    if (!paths.length || paths.length > 200) return emit('notify', '每次可拖入 1 至 200 个本机文件或文件夹')
    void uploadPaths(paths, false, path.value)
  },
  navigateTo: (target: string) => void goTo(target),
  refresh: () => void open(),
  downloadFile: (name: string) => void start(name),
  hasActiveTransfers: () => activeTasks.value.length > 0,
})
</script>

<template>
  <div
    class="sftp"
    :data-session="id"
    @dragover.prevent
    @drop.prevent
  >
    <div v-if="dragHover !== undefined" class="drop-overlay" aria-live="polite">
      <Upload :size="26" />
      <strong v-if="locked || !directory || pathChanged || dragHover !== path">请先确认目标目录</strong>
      <strong v-else>松开上传到 {{ hostLabel }}</strong>
      <code>{{ dragHover }}</code>
      <small>支持多文件和整个文件夹</small>
    </div>
    <form class="path-line" @submit.prevent="commitPath">
      <button type="button" class="icon" title="主目录" :disabled="locked" @click="open('.')">
        <House />
      </button>
      <button
        type="button"
        class="icon"
        title="上一级"
        :disabled="locked || !directory || path === '/'"
        @click="goTo('..')"
      >
        <ArrowUp />
      </button>
      <div
        class="address-box"
        :class="{ editing: editingPath }"
        :title="`${path}（点击空白处编辑路径）`"
        @click="!editingPath && startEditPath()"
      >
        <input
          ref="pathInputRef"
          v-show="editingPath"
          v-model="pathInput"
          :disabled="locked"
          aria-label="远端目录"
          spellcheck="false"
          @blur="cancelEditPath"
          @keydown.esc.stop="cancelEditPath"
        />
        <div ref="crumbsRef" v-show="!editingPath" class="crumbs" aria-label="路径导航">
          <template v-if="breadcrumbs.length">
            <template v-for="(crumb, idx) in breadcrumbs" :key="crumb.target">
              <span v-if="idx > 1" class="crumb-sep" aria-hidden="true">/</span>
              <button
                type="button"
                class="crumb"
                :class="{ current: crumb.target === path }"
                :disabled="locked"
                @click.stop="crumb.target === path ? startEditPath() : open(crumb.target)"
              >
                {{ crumb.label }}
              </button>
            </template>
          </template>
          <span v-else class="crumb current">{{ pathInput || '.' }}</span>
        </div>
      </div>
      <button
        v-if="editingPath"
        class="icon"
        title="前往目录"
        :disabled="locked || !pathInput"
        @mousedown.prevent="commitPath"
      >
        <ArrowRight />
      </button>
      <button type="button" class="icon" title="刷新目录" :disabled="locked" @click="refreshDirectory()">
        <RefreshCw />
      </button>
      <button
        type="button"
        class="icon"
        :class="{ starred: isBookmarked }"
        :title="isBookmarked ? '取消收藏此目录' : '收藏当前目录为快捷书签'"
        :disabled="locked || !directory || !path.startsWith('/')"
        @click="emit('toggleBookmark', path)"
      >
        <Star />
      </button>
      <button
        type="button"
        class="icon"
        title="双向同步：让左侧终端 cd 到当前 SFTP 目录"
        :disabled="locked || !directory"
        @click="cdTerminalTo(path)"
      >
        <Terminal />
      </button>
    </form>
    <div v-if="bookmarks?.length" class="bm-bar row" aria-label="收藏目录书签">
      <button
        v-for="bm in bookmarks"
        :key="bm"
        type="button"
        class="bm-chip clip"
        :class="{ active: bm === path }"
        :title="bm"
        @click="open(bm)"
      >
        <Star :size="10" />{{ bm === '/' ? '/' : bm.split('/').filter(Boolean).slice(-2).join('/') }}
      </button>
    </div>
    <div class="file-line">
      <div class="search-box">
        <Search class="search-ico" :size="13" />
        <input
          v-model="query"
          type="search"
          placeholder="搜索文件（回车递归子目录）"
          aria-label="筛选名称"
          @input="showPage(0); if (!query) deepHits = null"
          @keydown.enter.prevent="runDeepFind"
        />
      </div>
      <button
        v-if="query.trim()"
        type="button"
        class="sort-btn"
        title="在子目录中递归按文件名查找（支持 * 通配符）"
        :disabled="deepSearching || unavailable"
        @click="runDeepFind"
      >
        {{ deepSearching ? '查找中' : '递归' }}
      </button>
      <button
        v-if="query.trim()"
        type="button"
        class="sort-btn"
        title="在当前目录下执行全文内容搜索 (grep)"
        :disabled="grepSearching || unavailable"
        @click="runGrepFind"
      >
        {{ grepSearching ? '搜索中' : '全文' }}
      </button>
      <button class="icon" title="增量同步 / 部署预览 / 目录对比 / 快速回滚" :disabled="unavailable" @click="syncDialogDir = path">
        <FolderGit2 />
      </button>
      <button class="icon" title="新建文本文件" :disabled="unavailable" @click="editText()">
        <FilePlus2 />
      </button>
      <button class="icon" title="新建目录" :disabled="unavailable" @click="startEdit()">
        <FolderPlus />
      </button>
      <button class="icon" title="递归上传本地文件夹" :disabled="unavailable" @click="chooseUpload(true)">
        <FolderUp />
      </button>
      <button
        type="button"
        class="icon history-trigger"
        :class="{ active: queueOpen, pulsing: activeTasks.length > 0 }"
        title="传输进度与历史下载/上传记录"
        aria-label="传输记录"
        @click="toggleTransferDrawer(activeTasks.length ? 'active' : 'downloads')"
      >
        <History />
        <i v-if="activeTasks.length" class="badge-dot">{{ activeTasks.length }}</i>
      </button>
      <button class="primary" title="上传文件（支持一次多选或拖入文件/文件夹）" :disabled="unavailable" @click="start()">
        <Upload />上传
      </button>
    </div>
    <div class="sort-bar row">
      <button
        type="button"
        class="sort-btn"
        :class="{ active: sortBy === 'name' }"
        @click="changeSort('name')"
      >
        名称
        <component :is="sortDesc ? ArrowDownWideNarrow : ArrowUpNarrowWide" v-if="sortBy === 'name'" :size="12" />
      </button>
      <button
        type="button"
        class="sort-btn"
        :class="{ active: sortBy === 'mtime' }"
        title="按修改时间排序（最新日志优先）"
        @click="changeSort('mtime')"
      >
        时间
        <component :is="sortDesc ? ArrowDownWideNarrow : ArrowUpNarrowWide" v-if="sortBy === 'mtime'" :size="12" />
      </button>
      <button
        type="button"
        class="sort-btn"
        :class="{ active: sortBy === 'size' }"
        @click="changeSort('size')"
      >
        大小
        <component :is="sortDesc ? ArrowDownWideNarrow : ArrowUpNarrowWide" v-if="sortBy === 'size'" :size="12" />
      </button>
      <div class="fill" />
      <button
        type="button"
        class="sort-btn"
        :class="{ active: selectMode }"
        title="批量勾选文件进行删除"
        @click="toggleSelectMode"
      >
        <CheckSquare v-if="selectMode" :size="12" /><Square v-else :size="12" />多选
      </button>
      <button
        type="button"
        class="sort-btn"
        :class="{ active: showHidden }"
        :aria-pressed="showHidden"
        :title="showHidden ? '当前显示隐藏文件（.开头），点击隐藏' : '当前已隐藏 .开头文件，点击显示'"
        @click="showHidden = !showHidden; showPage(0)"
      >
        <Eye v-if="showHidden" :size="12" /><EyeOff v-else :size="12" />隐藏文件
      </button>
    </div>

    <div v-if="diffBaseName" class="diff-banner between">
      <span class="clip row"><FileDiff :size="13" />对比基准：<strong>{{ diffBaseName }}</strong>（右键任意文件开始对比）</span>
      <button type="button" class="icon" title="取消对比基准" @click="emit('clearDiffBase')"><X :size="13" /></button>
    </div>

    <div v-if="selectMode && selectedNames.length" class="batch-bar between">
      <span>已选 <strong>{{ selectedNames.length }}</strong> 项</span>
      <div class="row">
        <button type="button" class="sort-btn" :disabled="unavailable" @click="downloadDir(selectedNames[0], [...selectedNames])">
          <Download :size="12" />下载
        </button>
        <button type="button" class="batch-del" :disabled="unavailable" @click="deleteSelected">
          <Trash2 :size="12" />批量删除
        </button>
        <button type="button" class="sort-btn" @click="selectedNames = []">清空</button>
      </div>
    </div>

    <!-- Pinned live transfer progress bar whenever any upload/download is active -->
    <div v-if="activeTasks.length && (!queueOpen || queueTab !== 'active')" class="live-banner">
      <div v-for="t in activeTasks.slice(0, 2)" :key="t.taskId" class="live-item">
        <div class="file-line">
          <Upload v-if="t.kind.startsWith('upload')" :size="13" class="dir-up" />
          <Download v-else :size="13" class="dir-down" />
          <span class="truncate" :title="t.currentFile || t.label">{{ t.label }}</span>
          <strong class="queue-pct">{{ taskPercent(t) }}</strong>
          <button
            type="button"
            class="queue-act"
            :disabled="t.cancelling"
            @click="cancelTask(t.taskId)"
          >
            {{ t.cancelling ? '停止中' : '暂停' }}
          </button>
        </div>
        <div class="prog-track" role="progressbar" :aria-valuenow="taskPercentNum(t)" aria-valuemin="0" aria-valuemax="100">
          <div
            class="prog-fill running"
            :class="{ indeterminate: !t.total }"
            :style="{ width: t.total ? taskPercentNum(t) + '%' : '35%' }"
          />
        </div>
        <div class="queue-meta between">
          <span class="truncate">
            {{ bytes(t.done) }} / {{ bytes(t.total) }}
            <template v-if="t.speedBps > 0"> · {{ bytes(t.speedBps) }}/s</template>
            <template v-if="t.filesTotal"> · {{ t.filesDone ?? 0 }}/{{ t.filesTotal }} 文件</template>
          </span>
          <span v-if="t.speedBps > 0 && t.total > t.done" class="eta-tag">
            {{ formatEta(t.total - t.done, t.speedBps) }}
          </span>
        </div>
      </div>
    </div>
    <form v-if="edit" class="file-line" @submit.prevent="saveName" @keydown.esc.stop="stopEdit">
      <span>{{ edit.original ? '重命名' : '新目录' }}</span>
      <input
        ref="nameInput"
        v-model="draft"
        aria-label="新名称"
        :disabled="saving"
        placeholder="输入名称"
        spellcheck="false"
      />
      <button class="icon" title="确定" :disabled="saving"><Check /></button>
      <button type="button" class="icon" title="取消" :disabled="saving" @click="stopEdit"><X /></button>
    </form>
    <form
      v-if="chmodTarget"
      class="file-line"
      @submit.prevent="applyChmod"
      @keydown.esc.stop="chmodTarget = undefined"
    >
      <span class="truncate" :title="chmodTarget.name">权限 {{ chmodTarget.name }}</span>
      <input
        ref="chmodInput"
        v-model="chmodTarget.octal"
        class="chmod-input"
        aria-label="八进制权限"
        :disabled="saving"
        placeholder="755"
        maxlength="4"
      />
      <button class="icon" title="应用权限" :disabled="saving"><Check /></button>
      <button type="button" class="icon" title="取消" :disabled="saving" @click="chmodTarget = undefined">
        <X />
      </button>
    </form>
    <div v-if="error" role="alert" class="file-error">
      <span>{{ error }}</span>
      <button class="icon" title="关闭提示" @click="error = ''"><X /></button>
    </div>

    <FileSearchResults
      :deep-hits="deepHits"
      :grep-hits="grepHits"
      @open-deep-hit="openDeepHit"
      @open-grep-hit="openGrepHit"
      @clear-deep="deepHits = null"
      @clear-grep="grepHits = null"
    />

    <div
      ref="list"
      class="file-list"
      :aria-busy="listing"
      @contextmenu.prevent.self="openBlankMenu"
    >
      <div
        v-for="item in visible"
        :key="item.name"
        class="file-row"
        :class="{ selected: selectedNames.includes(item.name) }"
        :title="item.details + '\n右键可打开完整文件菜单'"
        @keydown.f2.prevent="startEdit(item.name)"
        @contextmenu.prevent.stop="openItemMenu($event, item)"
      >
        <input
          v-if="selectMode"
          type="checkbox"
          class="row-check"
          :checked="selectedNames.includes(item.name)"
          :aria-label="'选择 ' + item.name"
          @change="toggleSelect(item.name)"
        />
        <button
          v-if="item.dir || item.symlink"
          class="file-name"
          :disabled="locked"
          @click="selectMode ? toggleSelect(item.name) : open(child(item.name))"
        >
          <Link2 v-if="item.symlink" /><Folder v-else /><bdi>{{ item.name }}</bdi>
        </button>
        <button
          v-else-if="isImageFile(item.name)"
          class="file-name"
          :disabled="unavailable"
          title="点击直接预览图片（上限 5 MiB）"
          @click="selectMode ? toggleSelect(item.name) : emit('previewImage', { id, path, name: item.name })"
        >
          <ImageIcon /><bdi>{{ item.name }}</bdi>
        </button>
        <button
          v-else
          class="file-name"
          :disabled="unavailable"
          title="查看或在线编辑 UTF-8 文本（上限 1 MiB）"
          @click="selectMode ? toggleSelect(item.name) : editText(item.name)"
        >
          <FileText /><bdi>{{ item.name }}</bdi>
        </button>
        <span v-if="item.shortTime" class="file-time">{{ item.shortTime }}</span>
        <span v-if="!item.dir && !item.symlink" class="file-size">{{ item.formattedSize }}</span>
        <button
          class="icon"
          :title="'重命名 ' + item.name"
          :disabled="unavailable"
          @click="startEdit(item.name)"
        >
          <Pencil />
        </button>
        <button
          v-if="!item.dir"
          class="icon"
          :title="'下载 ' + item.name"
          :disabled="unavailable"
          @click="start(item.name)"
        >
          <Download />
        </button>
        <button
          v-else-if="!item.symlink"
          class="icon"
          :title="'递归下载目录 ' + item.name"
          :disabled="unavailable"
          @click="downloadDir(item.name)"
        >
          <FolderDown />
        </button>
        <button
          class="icon danger"
          :title="'删除 ' + item.name"
          :disabled="unavailable"
          @click="removeEntry(item)"
        >
          <Trash2 />
        </button>
      </div>
      <div v-if="!visible.length" class="file-empty" @contextmenu.prevent.stop="openBlankMenu">
        <FolderOpen :size="28" />
        <span v-if="listing">正在读取目录…</span>
        <button v-else-if="!directory" @click="open()">重新读取</button>
        <span v-else>{{ query ? '没有匹配的文件' : '此目录为空 · 可拖入文件或右键上传' }}</span>
      </div>
    </div>

    <div v-if="queueOpen || tasks.length || pendingJobs.length" class="queue-box">
      <div class="queue-head row">
        <button type="button" class="queue-toggle row fill" @click="queueOpen = !queueOpen">
          <ListChecks :size="14" />
          <span>传输中心</span>
          <span v-if="pendingJobs.length" class="live-pill">{{ pendingJobs.length }} 待续传</span>
          <span v-if="activeTasks.length" class="live-pill">{{ activeTasks.length }} 进行中</span>
          <ChevronDown v-if="queueOpen" :size="14" /><ChevronUp v-else :size="14" />
        </button>
        <button
          v-if="queueOpen && queueTab !== 'active' && hostKey"
          type="button"
          class="sort-btn"
          :class="{ active: historyOnlyHost }"
          title="切换仅看当前主机或全部主机历史"
          @click="historyOnlyHost = !historyOnlyHost"
        >
          {{ historyOnlyHost ? '本主机' : '全部' }}
        </button>
        <button
          v-if="queueOpen && queueTab === 'active' && finishedCount"
          type="button"
          class="queue-clear"
          @click="clearFinished"
        >
          清空已完成
        </button>
        <button
          v-else-if="queueOpen && queueTab === 'downloads' && downloadHistory.length"
          type="button"
          class="queue-clear"
          @click="clearTransferHistory('download', historyOnlyHost ? hostKey : undefined)"
        >
          清空
        </button>
        <button
          v-else-if="queueOpen && queueTab === 'uploads' && uploadHistory.length"
          type="button"
          class="queue-clear"
          @click="clearTransferHistory('upload', historyOnlyHost ? hostKey : undefined)"
        >
          清空
        </button>
      </div>
      <div v-if="queueOpen" class="queue-tabs" role="tablist" aria-label="传输分类">
        <button type="button" role="tab" :aria-selected="queueTab === 'active'" @click="queueTab = 'active'">
          队列 ({{ tasks.length }})
        </button>
        <button type="button" role="tab" :aria-selected="queueTab === 'downloads'" @click="queueTab = 'downloads'">
          下载记录 ({{ downloadHistory.length }})
        </button>
        <button type="button" role="tab" :aria-selected="queueTab === 'uploads'" @click="queueTab = 'uploads'">
          上传记录 ({{ uploadHistory.length }})
        </button>
      </div>
      <div v-if="queueOpen && queueTab === 'active'" class="queue-list">
        <div v-for="job in pendingJobs" :key="job.key" class="queue-item pending-job">
          <div class="file-line">
            <span class="truncate" :title="job.remote">{{ job.upload ? '上传' : '下载' }} {{ job.name }}</span>
            <button class="queue-act" :disabled="!!busyJob" @click="handlePending(job)">继续</button>
            <button class="queue-act" :disabled="!!busyJob" @click="handlePending(job,true)">放弃</button>
          </div>
          <small class="truncate" :title="job.local"><template v-if="job.scanning">待重新扫描</template><template v-else><template v-if="job.batch">已完成 {{ job.completed }}/{{ job.files }} 个文件 · </template>{{ bytes(job.source.size) }}</template> · {{ job.local }}</small>
        </div>
        <div v-if="!tasks.length && !pendingJobs.length" class="hist-empty">当前没有正在进行的上传或下载任务</div>
        <div v-for="t in tasks" :key="t.taskId" class="queue-item" :class="t.status">
          <div class="file-line">
            <Upload v-if="t.kind.startsWith('upload')" :size="12" class="dir-up" />
            <Download v-else :size="12" class="dir-down" />
            <span class="truncate" :title="t.currentFile || t.label">{{ t.label }}</span>
            <span v-if="t.status === 'running'" class="queue-pct">{{ taskPercent(t) }}</span>
            <span v-else class="queue-state">{{
              t.status === 'done' ? '完成' : t.status === 'paused' ? '已暂停' : t.status === 'cancelled' ? '已取消' : '失败'
            }}</span>
            <button
              v-if="t.status === 'running'"
              type="button"
              class="queue-act"
              :disabled="t.cancelling"
              @click="cancelTask(t.taskId)"
            >
              {{ t.cancelling ? '停止中' : '暂停' }}
            </button>
            <button
              v-else-if="!t.resumeKey && (t.status === 'failed' || t.status === 'cancelled')"
              type="button"
              class="icon"
              title="重新发起任务，续传请使用上方的继续按钮"
              @click="retryTask(t)"
            >
              <RotateCw />
            </button>
          </div>
          <div class="prog-track" role="progressbar" :aria-valuenow="taskPercentNum(t)" aria-valuemin="0" aria-valuemax="100">
            <div
              class="prog-fill"
              :class="[t.status, { indeterminate: t.status === 'running' && !t.total }]"
              :style="{ width: t.status === 'running' && !t.total ? '35%' : taskPercentNum(t) + '%' }"
            />
          </div>
          <div class="queue-meta between">
            <span v-if="t.status === 'running'" class="truncate">
              {{ bytes(t.done) }} / {{ bytes(t.total) }}
              <template v-if="t.speedBps > 0"> · {{ bytes(t.speedBps) }}/s</template>
              <template v-if="t.filesTotal"> · {{ t.filesDone ?? 0 }}/{{ t.filesTotal }} 文件</template>
            </span>
            <span v-else-if="t.error" class="truncate error-text" :title="t.error">{{ t.error }}</span>
            <span v-else class="truncate">{{ t.summary }}</span>
            <span v-if="t.status === 'running' && t.speedBps > 0 && t.total > t.done" class="eta-tag">
              {{ formatEta(t.total - t.done, t.speedBps) }}
            </span>
          </div>
        </div>
      </div>
      <div v-else-if="queueOpen && queueTab === 'downloads'" class="queue-list">
        <div v-if="!downloadHistory.length" class="hist-empty">暂无历史下载记录</div>
        <div v-for="rec in downloadHistory.slice(0, 40)" :key="rec.id" class="hist-item" :class="rec.status">
          <div class="file-line">
            <i class="hist-dot" :class="rec.status" />
            <span class="truncate hist-name" :title="rec.name">{{ rec.name }}</span>
            <span class="hist-meta">{{ rec.size ? bytes(rec.size) : '' }}</span>
            <button
              v-if="rec.localPath && rec.status === 'done'"
              type="button"
              class="icon"
              title="在 Windows 资源管理器中定位文件"
              @click="revealLocal(rec.localPath)"
            >
              <FolderSearch />
            </button>
            <button
              v-if="rec.hostKey === (hostKey || id) && rec.remotePath"
              type="button"
              class="icon"
              title="重新下载此文件"
              :disabled="unavailable"
              @click="redownloadHistory(rec)"
            >
              <RotateCw />
            </button>
            <button type="button" class="icon" title="移除记录" @click="removeTransferRecord(rec.id)">
              <X />
            </button>
          </div>
          <div class="hist-sub between">
            <span class="truncate" :title="rec.localPath || rec.remotePath">
              {{ rec.error || rec.localPath || rec.remotePath }}
            </span>
            <span class="hist-time">
              {{ formatShortTimestamp(rec.finishedAt)
              }}<template v-if="rec.durationMs"> · {{ formatDuration(rec.durationMs) }}</template>
            </span>
          </div>
        </div>
      </div>
      <div v-else-if="queueOpen && queueTab === 'uploads'" class="queue-list">
        <div v-if="!uploadHistory.length" class="hist-empty">暂无历史上传记录</div>
        <div v-for="rec in uploadHistory.slice(0, 40)" :key="rec.id" class="hist-item" :class="rec.status">
          <div class="file-line">
            <i class="hist-dot" :class="rec.status" />
            <span class="truncate hist-name" :title="rec.name">{{ rec.name }}</span>
            <span class="hist-meta">{{ rec.size ? bytes(rec.size) : '' }}</span>
            <button
              v-if="rec.localPath"
              type="button"
              class="icon"
              title="在 Windows 资源管理器中定位本地源文件"
              @click="revealLocal(rec.localPath)"
            >
              <FolderSearch />
            </button>
            <button
              v-if="rec.hostKey === (hostKey || id) && rec.remotePath"
              type="button"
              class="icon"
              title="前往远端目标目录并高亮文件"
              :disabled="locked"
              @click="openUploadRemote(rec)"
            >
              <FolderOpen />
            </button>
            <button type="button" class="icon" title="移除记录" @click="removeTransferRecord(rec.id)">
              <X />
            </button>
          </div>
          <div class="hist-sub between">
            <span class="truncate" :title="rec.remotePath">{{ rec.error || '→ ' + rec.remotePath }}</span>
            <span class="hist-time">
              {{ formatShortTimestamp(rec.finishedAt)
              }}<template v-if="rec.durationMs"> · {{ formatDuration(rec.durationMs) }}</template>
            </span>
          </div>
        </div>
      </div>
    </div>
    <div v-else-if="result" class="file-done" role="status">
      <span class="truncate" :title="result">{{ result }}</span>
      <button class="icon" title="关闭提示" @click="result = ''"><X /></button>
    </div>
    <div class="file-count">
      <span>{{ listing ? '读取中…' : filtered.length + ' 项' }}</span>
      <button
        type="button"
        class="icon"
        :disabled="unavailable || !cwd"
        :title="cwd ? '立即同步到终端目录：' + cwd : '等待远端 Shell 报告目录'"
        aria-label="同步终端目录"
        @click="syncToTerminal(true)"
      >
        <LocateFixed />
      </button>
      <label class="check" :title="cwd ? '当前终端目录：' + cwd : '自动跟随远端终端切换目录（支持 OSC 7 与标准 Shell 标题）'"
        ><input type="checkbox" v-model="follow" />跟随终端</label
      >
      <template v-if="pages > 1">
        <button class="icon" title="上一页" :disabled="!page" @click="showPage(page - 1)">
          <ChevronLeft />
        </button>
        {{ page + 1 }} / {{ pages }}
        <button class="icon" title="下一页" :disabled="page + 1 >= pages" @click="showPage(page + 1)">
          <ChevronRight />
        </button>
      </template>
    </div>
    <div v-if="follow && !cwd" class="file-hint">在终端执行 cd 后将自动跟随目录</div>
    <LogViewer v-if="logFile && active" :file="logFile" @close="logFile = undefined" />
    <SyncDeployDialog
      v-if="syncDialogDir"
      :id="id"
      :remote-dir="syncDialogDir"
      :host-label="hostLabel"
      @close="syncDialogDir = ''"
      @done="onSyncDone"
    />
    <Modal v-if="folderChoice" title="覆盖同名文件" @close="folderChoice = undefined">
      <div class="folder-choice">
        <strong>{{ folderChoice.paths[0] }} → {{ hostLabel }} · {{ folderChoice.target }}</strong>
        <p>将合并目录并覆盖同名文件，不删除远端其他文件。默认保留同名文件权限。</p>
        <label class="row"><input type="checkbox" v-model="repairRead" />修复站点读取权限（Nginx 报 403 时使用）</label>
        <small v-if="repairRead" class="site-note">站点资源将设为 0644，其他用户也能进入所选目录及子目录。请确认本地和远端目录仅含公开资源。</small>
      </div>
      <div class="actions">
        <button class="secondary" @click="folderChoice = undefined">取消</button>
        <button class="primary" @click="submitFolder()">覆盖上传</button>
      </div>
    </Modal>
    <ContextMenu ref="ctxMenu" />
  </div>
</template>

<style scoped>
.folder-choice { display: grid; gap: 10px; line-height: 1.65; overflow-wrap: anywhere; }
.folder-choice p { margin: 0; }
.site-note { color: var(--danger); }
.sftp {
  position: relative;
  flex: 1;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  font-size: 12px;
  color: var(--ink);
  overflow: hidden;
  overscroll-behavior: contain;
  container-type: inline-size;
}
.drop-overlay {
  position: absolute;
  inset: 8px;
  z-index: 20;
  border-radius: 12px;
  border: 2px dashed var(--accent);
  background: color-mix(in srgb, var(--card) 94%, var(--soft));
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  color: var(--blue);
  pointer-events: none;
  text-align: center;
  padding: 16px;
}
.drop-overlay code, .drop-overlay strong { max-width: 100%; overflow-wrap: anywhere; }
.drop-overlay small {
  color: var(--muted);
}
.path-line,
.file-line,
.file-count,
.file-row,
.file-name,
.file-error,
.file-done {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}
.address-box {
  flex: 1;
  min-width: 0;
  height: 30px;
  display: flex;
  align-items: center;
  background: var(--field);
  border: 1px solid var(--line);
  border-radius: 7px;
  padding: 0 6px;
  cursor: text;
  transition: border-color 0.14s var(--ease-out), box-shadow 0.14s var(--ease-out);
}
.address-box:hover {
  border-color: var(--line-strong);
}
.address-box.editing {
  padding: 0;
  border-color: var(--accent);
  box-shadow: 0 0 0 2px var(--accent-soft);
}
.address-box input {
  border: 0 !important;
  background: transparent !important;
  height: 28px !important;
  padding: 0 8px !important;
  outline: none !important;
}
.crumbs {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
  gap: 1px;
  overflow-x: auto;
  scrollbar-width: none;
  font-family: var(--mono);
  font-size: 12px;
}
.crumb {
  height: auto !important;
  padding: 2px 5px !important;
  color: var(--muted);
  border-radius: 4px;
  white-space: nowrap;
}
.crumb:hover:not(:disabled) {
  background: var(--hover);
  color: var(--ink);
}
.crumb.current {
  color: var(--blue);
  font-weight: 600;
}
.crumb-sep {
  color: var(--muted);
  opacity: 0.65;
  flex: none;
}
.search-box {
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
}
.search-ico {
  position: absolute;
  left: 8px;
  color: var(--muted);
  pointer-events: none;
  width: 13px !important;
  height: 13px !important;
}
.search-box input {
  padding-left: 26px !important;
}
.sftp input:not([type='checkbox']) {
  min-width: 0;
  flex: 1;
  height: 31px;
  padding-block: 4px;
}
.chmod-input {
  flex: 0 0 64px !important;
  font-family: var(--mono);
  text-align: center;
}
.file-hint {
  color: var(--muted);
}
.sort-bar {
  gap: 3px;
}
.sort-btn {
  height: 22px !important;
  padding: 0 6px !important;
  font-size: 11px;
  color: var(--muted);
  border-radius: 5px;
  gap: 3px;
}
.sort-btn.active {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.path-line input,
.file-size {
  font-family: var(--mono, Consolas, monospace);
}
.sftp button {
  flex: none;
  height: 30px;
  gap: 5px;
  padding: 4px 8px;
}
.sftp .icon {
  width: 26px;
  height: 26px;
  padding: 4px;
  color: var(--muted);
}
.sftp .icon.danger:hover:not(:disabled) {
  color: var(--danger);
}
.sftp svg {
  flex-shrink: 0;
  width: 15px;
  height: 15px;
}
.sftp button:disabled {
  opacity: 0.45;
  cursor: default;
}
.file-list {
  flex: 1;
  min-height: 78px;
  overflow: auto;
  overscroll-behavior: contain;
  border-block: 1px solid var(--line);
  padding-block: 4px;
}
.file-row {
  gap: 1px;
  min-height: 33px;
  border-radius: 6px;
}
.file-row:hover,
.file-row:focus-within {
  background: var(--soft);
}
.file-row .file-name {
  flex: 1 1 auto;
  color: inherit;
  justify-content: flex-start;
  text-align: left;
  gap: 7px;
  padding: 4px;
}
.file-name svg {
  color: var(--muted);
}
button.file-name svg {
  color: var(--blue);
}
.file-name bdi,
.truncate {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: pre;
}
.truncate,
.file-count span {
  flex: 1;
}
.file-size {
  color: var(--muted);
  font-size: 11px;
  padding-right: 3px;
}
.file-time {
  display: none;
  color: var(--muted);
  font: 10.5px var(--mono);
  padding-right: 4px;
  white-space: nowrap;
}
@container (max-width: 285px) {
  .sort-bar { gap: 1px; flex-wrap: wrap; }
  .sort-bar .sort-btn { padding-inline: 3px !important; gap: 3px; }
  .sort-bar .sort-btn svg { width: 13px; height: 13px; }
}
@container (min-width: 390px) {
  .file-time {
    display: inline;
  }
}
.starred {
  color: #e7a634 !important;
}
.starred svg {
  fill: currentColor;
}
.bm-bar {
  gap: 4px;
  overflow-x: auto;
  scrollbar-width: none;
}
.bm-chip {
  height: 22px !important;
  padding: 0 7px !important;
  font-size: 11px;
  border-radius: 999px;
  background: var(--page);
  border: 1px solid var(--line);
  color: var(--sub);
  max-width: 140px;
}
.bm-chip.active {
  border-color: var(--accent);
  background: var(--soft);
  color: var(--blue);
}
.file-empty {
  display: grid;
  justify-items: center;
  gap: 7px;
  padding: 20px 0;
  color: var(--muted);
}
.file-empty svg {
  width: 28px;
  height: 28px;
}
.file-count,
.queue-box {
  color: var(--muted);
  font-variant-numeric: tabular-nums;
}
.queue-box {
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--page);
  padding: 5px 7px;
  display: grid;
  gap: 5px;
}
.queue-head {
  gap: 4px;
}
.queue-toggle {
  height: 24px !important;
  padding: 2px 4px !important;
  justify-content: flex-start;
  color: var(--sub);
  font-size: 11.5px;
  font-weight: 600;
}
.queue-clear {
  height: 22px !important;
  padding: 2px 6px !important;
  font-size: 11px;
  color: var(--blue);
}
.queue-list {
  max-height: 175px;
  overflow: auto;
  display: grid;
  gap: 7px;
  padding-top: 5px;
  border-top: 1px solid var(--line);
}
.queue-tabs {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 3px;
  padding: 2px;
  border-radius: 7px;
  background: var(--card);
  border: 1px solid var(--line);
}
.queue-tabs button {
  height: 22px !important;
  padding: 0 4px !important;
  font-size: 11px;
  color: var(--muted);
  border-radius: 5px;
}
.queue-tabs button[aria-selected='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.live-pill {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 99px;
  background: color-mix(in srgb, var(--accent) 16%, transparent);
  color: var(--blue);
}
.history-trigger {
  position: relative;
}
.history-trigger.active {
  background: var(--soft);
  color: var(--blue) !important;
}
.badge-dot {
  position: absolute;
  top: -2px;
  right: -2px;
  min-width: 14px;
  height: 14px;
  padding: 0 3px;
  border-radius: 99px;
  background: var(--accent);
  color: #fff;
  font: 600 9.5px/14px var(--mono);
  font-style: normal;
  text-align: center;
}
.live-banner {
  border: 1px solid color-mix(in srgb, var(--accent) 32%, var(--line));
  border-radius: 9px;
  background: color-mix(in srgb, var(--accent) 7%, var(--card));
  padding: 7px 9px;
  display: grid;
  gap: 7px;
}
.live-item,
.queue-item {
  display: grid;
  gap: 4px;
  font-size: 11px;
}
.dir-up {
  color: var(--blue);
}
.dir-down {
  color: var(--green);
}
.prog-track {
  width: 100%;
  height: 6px;
  border-radius: 99px;
  background: color-mix(in srgb, var(--line) 85%, transparent);
  overflow: hidden;
}
.prog-fill {
  height: 100%;
  border-radius: 99px;
  background: linear-gradient(90deg, #3565e8, #38bdf8, #3565e8);
  background-size: 200% 100%;
  transition: width 0.14s linear;
}
.prog-fill.running {
  animation: prog-shimmer 1.4s linear infinite;
}
.prog-fill.indeterminate {
  animation: prog-slide 1.2s ease-in-out infinite;
}
.prog-fill.done {
  background: var(--green);
}
.prog-fill.failed,
.prog-fill.paused,
.prog-fill.cancelled {
  background: var(--danger);
}
@keyframes prog-shimmer {
  0% {
    background-position: 100% 0;
  }
  100% {
    background-position: -100% 0;
  }
}
@keyframes prog-slide {
  0% {
    transform: translateX(-100%);
  }
  100% {
    transform: translateX(300%);
  }
}
.eta-tag {
  font-family: var(--mono);
  color: var(--blue);
  flex: none;
  font-size: 10.5px;
}
.hist-empty {
  text-align: center;
  color: var(--muted);
  padding: 12px 0;
  font-size: 11.5px;
}
.hist-item {
  display: grid;
  gap: 2px;
  padding: 4px 0;
  font-size: 11px;
}
.hist-item + .hist-item {
  border-top: 1px solid var(--line);
}
.hist-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  flex: none;
  background: var(--green);
}
.hist-dot.failed,
.hist-dot.cancelled {
  background: var(--danger);
}
.hist-name {
  font-weight: 500;
  color: var(--ink);
}
.hist-meta {
  font-family: var(--mono);
  color: var(--muted);
  font-size: 10.5px;
  flex: none;
}
.hist-sub {
  font-size: 10.5px;
  color: var(--muted);
  gap: 8px;
}
.hist-time {
  flex: none;
  font-family: var(--mono);
}
.batch-bar,
.diff-banner {
  padding: 5px 8px;
  border-radius: 7px;
  background: var(--soft);
  color: var(--ink);
  font-size: 11.5px;
  gap: 6px;
}
.diff-banner svg {
  color: var(--blue);
}
.batch-del {
  height: 23px !important;
  padding: 0 8px !important;
  font-size: 11px;
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  color: var(--danger);
  border-radius: 5px;
}
.batch-del:hover:not(:disabled) {
  background: var(--danger);
  color: #fff;
}
.file-row.selected {
  background: var(--soft);
}
.row-check {
  flex: 0 0 15px !important;
  width: 15px !important;
  height: 15px !important;
  min-width: 15px !important;
  margin: 0 4px 0 6px;
  padding: 0 !important;
  cursor: pointer;
}
.queue-act {
  height: 22px !important;
  padding: 1px 6px !important;
  font-size: 11px;
}
.queue-pct {
  font-family: var(--mono);
  color: var(--blue);
}
.queue-state {
  font-size: 10.5px;
}
.queue-item.done .queue-state {
  color: var(--green);
}
.queue-item.failed .queue-state,
.error-text {
  color: var(--danger);
}
.queue-meta {
  font-size: 10.5px;
  color: var(--muted);
}
.file-error {
  color: var(--danger, #d14b4b);
  align-items: flex-start;
  line-height: 1.5;
}
.file-error span {
  flex: 1;
  overflow-wrap: anywhere;
  max-height: 90px;
  overflow: auto;
}
.file-done {
  color: var(--green, var(--blue));
}
</style>
