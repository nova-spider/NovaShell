<script setup lang="ts">
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, shallowRef, watch } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { Activity, Cable, Columns2, FolderOpen, X } from 'lucide-vue-next'
import { key, label, type DockMode, type Tab, type RemoteText } from './model'
import type { RemoteDiffRef } from './RemoteDiffDialog.vue'

const RemoteTextDialog = defineAsyncComponent(() => import('./RemoteTextDialog.vue'))
const RemoteImageDialog = defineAsyncComponent(() => import('./RemoteImageDialog.vue'))
const RemoteDiffDialog = defineAsyncComponent(() => import('./RemoteDiffDialog.vue'))
const FilePanel = defineAsyncComponent(() => import('./FilePanel.vue'))
const MonitorPanel = defineAsyncComponent(() => import('./MonitorPanel.vue'))
const TunnelPanel = defineAsyncComponent(() => import('./TunnelPanel.vue'))

const props = defineProps<{
  tabs: Tab[]
  current?: Tab
  bookmarks?: Record<string, string[]>
}>()
const emit = defineEmits<{
  notify: [text: string]
  runCommand: [command: string]
  toggleBookmark: [hostKey: string, dir: string]
}>()
const panel = defineModel<DockMode>({ required: true })
const followTerminal = defineModel<boolean>('followTerminal', { default: true })

const editing = shallowRef<RemoteText>()
const previewingImage = shallowRef<RemoteText>()
const diffBase = shallowRef<RemoteDiffRef>()
const diffPair = shallowRef<{ left: RemoteDiffRef; right: RemoteDiffRef }>()
const saved = shallowRef<RemoteText>()
let hovered: FilePanelHandle | undefined
type FilePanelHandle = {
  invalidate: () => void
  triggerUpload: () => void
  hoverDrop: (over: boolean) => void
  receiveDrop: (paths: string[]) => void
  navigateTo: (target: string) => void
  refresh: () => void
  downloadFile?: (name: string) => void
  hasActiveTransfers?: () => boolean
}
const fileRefs = new Map<string, FilePanelHandle>()
function registerFilePanel(id: string, el: unknown) {
  if (el) fileRefs.set(id, el as FilePanelHandle)
  else fileRefs.delete(id)
}

function onSetDiffBase(ref: RemoteDiffRef) {
  diffBase.value = ref
  emit('notify', `已将「${ref.name}」设为对比基准，右键任意文件即可 Diff 对比`)
}
function onCompareDiff(right: RemoteDiffRef) {
  if (!diffBase.value) return
  diffPair.value = { left: diffBase.value, right }
}
function onSaved(text: RemoteText) {
  saved.value = text
  if (text.name !== editing.value?.name) editing.value = undefined
}

const ready = computed(() => props.tabs.filter((t) => t.native && t.state === 'ready'))
const shown = computed(() => ready.value.find((t) => t.id === props.current?.id))
const editingConnected = computed(() => !!editing.value && ready.value.some((t) => t.id === editing.value!.id))
const dual = shallowRef(false)
const showMiniMonitor = shallowRef(
  (() => {
    try {
      return localStorage.getItem('dockMiniMonitor') !== '0'
    } catch {
      return true
    }
  })(),
)
watch(showMiniMonitor, (v) => {
  try {
    localStorage.setItem('dockMiniMonitor', v ? '1' : '0')
  } catch {}
})
const dualVisible = computed(() => dual.value && panel.value === 'files')
const showFiles = computed(() => panel.value === 'files')
const fileIds = shallowRef<string[]>([])
const withFiles = computed(() => ready.value.filter((t) => fileIds.value.includes(t.id)))

const defaultWidth = 348
const minWidth = 272
const maxWidth = 560
const savedWidth = (() => {
  try {
    const n = Number(localStorage.getItem('dockWidth'))
    return Number.isFinite(n) && n >= minWidth && n <= maxWidth ? n : 0
  } catch {
    return 0
  }
})()
const dockWidth = shallowRef(savedWidth || defaultWidth)
const userSized = shallowRef(savedWidth > 0)
const resizing = shallowRef(false)
watch(dockWidth, (w) => {
  if (userSized.value) {
    try {
      localStorage.setItem('dockWidth', String(w))
    } catch {}
  }
})
let dragStartX = 0
let dragStartWidth = defaultWidth

function clampWidth(value: number) {
  return Math.round(Math.min(maxWidth, Math.max(minWidth, value)))
}
function startResize(e: PointerEvent) {
  if (e.button !== 0) return
  const target = e.currentTarget as HTMLElement
  target.setPointerCapture(e.pointerId)
  dragStartX = e.clientX
  dragStartWidth = dockWidth.value
  resizing.value = true
  e.preventDefault()
}
function moveResize(e: PointerEvent) {
  if (!resizing.value) return
  userSized.value = true
  dockWidth.value = clampWidth(dragStartWidth + (dragStartX - e.clientX))
}
function stopResize(e: PointerEvent) {
  if (!resizing.value) return
  resizing.value = false
  const target = e.currentTarget as HTMLElement
  if (target.hasPointerCapture(e.pointerId)) target.releasePointerCapture(e.pointerId)
}
function stepResize(e: KeyboardEvent) {
  userSized.value = true
  if (e.key === 'ArrowLeft') dockWidth.value = clampWidth(dockWidth.value + 24)
  else if (e.key === 'ArrowRight') dockWidth.value = clampWidth(dockWidth.value - 24)
  else if (e.key === 'Home') dockWidth.value = minWidth
  else if (e.key === 'End') dockWidth.value = maxWidth
  else if (e.key === 'Enter' || e.key === ' ') {
    dockWidth.value = defaultWidth
    userSized.value = false
  } else return
  e.preventDefault()
  e.stopPropagation()
}

async function ensureFilesPanel(): Promise<FilePanelHandle | undefined> {
  const activeSession = shown.value
  if (!activeSession) return undefined
  if (!showFiles.value) panel.value = 'files'
  for (let i = 0; i < 15; i++) {
    await nextTick()
    const instance = fileRefs.get(activeSession.id)
    if (instance) return instance
    await new Promise((r) => setTimeout(r, 30))
  }
  return undefined
}

async function uploadToActive() {
  const instance = await ensureFilesPanel()
  instance?.triggerUpload()
}

function dropTarget(position: { x: number; y: number }) {
  const tab = shown.value
  if (!tab || !showFiles.value || document.querySelector('dialog[open]')) return
  const scale = window.devicePixelRatio || 1
  const pane = document.elementFromPoint(position.x / scale, position.y / scale)?.closest<HTMLElement>('.sftp')
  if (!pane || pane.dataset.session !== tab.id) return
  return fileRefs.get(pane.dataset.secondary ? 'second-' + tab.id : tab.id)
}

function hover(target?: FilePanelHandle) {
  if (hovered === target) return
  hovered?.hoverDrop(false)
  hovered = target
  hovered?.hoverDrop(true)
}
watch([shown, panel, dual], () => hover())

async function openRemotePath(rawPath: string) {
  const activeSession = shown.value
  if (!activeSession || !rawPath.startsWith('/')) return
  const instance = await ensureFilesPanel()
  const lastSlash = rawPath.lastIndexOf('/')
  const name = rawPath.slice(lastSlash + 1)
  const looksLikeFile = name.includes('.') && !rawPath.endsWith('/')
  if (looksLikeFile && name) {
    const dir = lastSlash > 0 ? rawPath.slice(0, lastSlash) : '/'
    instance?.navigateTo(dir)
    editing.value = { id: activeSession.id, path: dir, name }
  } else {
    instance?.navigateTo(rawPath)
  }
}

let unlistenDrop: (() => void) | undefined
let unlistenExtEdit: (() => void) | undefined
onMounted(async () => {
  if (!isTauri()) return
  try {
    unlistenDrop = await getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload
      if (payload.type === 'leave') return hover()
      const target = dropTarget(payload.position)
      if (payload.type !== 'drop') return hover(target)
      if (target && (!hovered || target === hovered)) target.receiveDrop(payload.paths)
      else if (target) emit('notify', '上传面板已改变，请重新拖入文件')
      hover()
    })
  } catch {
    emit('notify', '未能启用拖放上传，请使用 SFTP 上传按钮')
  }
  try {
    unlistenExtEdit = await listen<{ id: string; path: string; name: string; ok: boolean; message: string }>(
      'external-edit-saved',
      (event) => {
        emit('notify', event.payload.message)
        if (event.payload.ok) fileRefs.get(event.payload.id)?.refresh()
      },
    )
  } catch {
    // Running outside Tauri desktop runtime
  }
})
onBeforeUnmount(() => {
  unlistenDrop?.()
  unlistenExtEdit?.()
})

const MAX_CACHED_FILE_PANELS = 4
watch(
  [shown, showFiles, ready],
  () => {
    const ids = new Set(ready.value.map((t) => t.id))
    const active = fileIds.value.filter((id) => ids.has(id))
    if (shown.value && showFiles.value) {
      const idx = active.indexOf(shown.value.id)
      if (idx >= 0) active.splice(idx, 1)
      active.push(shown.value.id)
    }
    while (active.length > MAX_CACHED_FILE_PANELS) {
      const evictIdx = active.findIndex(
        (id) => id !== shown.value?.id && !fileRefs.get(id)?.hasActiveTransfers?.(),
      )
      if (evictIdx < 0) break
      active.splice(evictIdx, 1)
    }
    fileIds.value = active
  },
  { immediate: true },
)
function refreshFiles(id: string) {
  fileRefs.get(id)?.invalidate()
  fileRefs.get('second-' + id)?.invalidate()
}
function hasActiveTransfers() {
  return [...fileRefs.values()].some(panel => panel.hasActiveTransfers?.())
}
defineExpose({ uploadToActive, openRemotePath, refreshFiles, hasActiveTransfers })
</script>
<template>
  <div
    v-show="shown && panel"
    class="dock"
    :class="{ dual: dualVisible }"
    :style="{ width: dualVisible ? 'min(760px, 80cqw)' : userSized ? dockWidth + 'px' : `clamp(268px, 30cqw, ${defaultWidth}px)` }"
  >
    <div
      role="separator"
      tabindex="0"
      class="dock-handle"
      :class="{ dragging: resizing }"
      aria-orientation="vertical"
      aria-label="调整侧边面板宽度"
      :aria-valuenow="dockWidth"
      :aria-valuemin="minWidth"
      :aria-valuemax="maxWidth"
      title="拖动调整面板宽度，双击还原默认宽度"
      @pointerdown="startResize"
      @pointermove="moveResize"
      @pointerup="stopResize"
      @pointercancel="stopResize"
      @lostpointercapture="resizing = false"
      @dblclick="dockWidth = defaultWidth"
      @keydown="stepResize"
    />
    <div class="row dock-tabs">
      <button
        :class="{ chosen: panel === 'files' }"
        title="SFTP 文件与资源概览"
        @click="panel = 'files'"
      >
        <FolderOpen />SFTP
      </button>
      <button :class="{ chosen: panel === 'metrics' }" @click="panel = 'metrics'">
        <Activity />监控
      </button>
      <button :class="{ chosen: panel === 'tunnels' }" @click="panel = 'tunnels'">
        <Cable />隧道
      </button>
      <button title="收起面板" aria-label="收起面板" class="icon" @click="panel = ''"><X /></button>
    </div>
    <MonitorPanel
      v-if="panel === 'files' && showMiniMonitor && shown"
      :id="shown.id"
      :host-label="label(shown)"
      :active="true"
      compact
      @expand="panel = 'metrics'"
    />
    <div v-if="panel === 'files'" class="sftp-strip between">
      <button
        type="button"
        class="strip-btn"
        :aria-pressed="dual"
        @click="dual = !dual"
      >
        <Columns2 :size="13" />{{ dual ? '关闭双目录' : '双目录浏览' }}
      </button>
      <button
        type="button"
        class="strip-btn"
        :aria-pressed="showMiniMonitor"
        :title="showMiniMonitor ? '收起顶部资源概览，腾出更多文件空间' : '显示顶部 CPU / 内存 / 磁盘概览'"
        @click="showMiniMonitor = !showMiniMonitor"
      >
        <Activity :size="13" />{{ showMiniMonitor ? '隐藏概览' : '资源概览' }}
      </button>
    </div>
    <div v-show="showFiles" class="file-panes">
    <FilePanel
      v-for="t in withFiles"
      v-show="shown?.id === t.id && showFiles"
      :key="t.id"
      :ref="(el) => registerFilePanel(t.id, el)"
      v-model:follow="followTerminal"
      :id="t.id"
      :host-key="key(t)"
      :host-label="label(t)"
      :diff-base-name="diffBase?.name"
      :bookmarks="bookmarks?.[key(t)] ?? []"
      :active="shown?.id === t.id && showFiles && !editing"
      :cwd="t.cwd"
      :saved="saved"
      @toggle-bookmark="emit('toggleBookmark', key(t), $event)"
      @edit-text="editing = $event"
      @preview-image="previewingImage = $event"
      @set-diff-base="onSetDiffBase"
      @compare-diff="onCompareDiff"
      @clear-diff-base="diffBase = undefined"
      @notify="emit('notify', $event)"
      @run-command="emit('runCommand', $event)"
    />
    <FilePanel
      v-for="t in (dualVisible && shown ? [shown] : [])"
      v-show="shown?.id === t.id && showFiles"
      :key="'second-' + t.id"
      :ref="(el) => registerFilePanel('second-' + t.id, el)"
      data-secondary="true"
      :follow="false"
      :id="t.id"
      :host-key="key(t)"
      :host-label="label(t)"
      :diff-base-name="diffBase?.name"
      :bookmarks="bookmarks?.[key(t)] ?? []"
      :active="shown?.id === t.id && showFiles && !editing"
      :cwd="t.cwd"
      :saved="saved"
      @toggle-bookmark="emit('toggleBookmark', key(t), $event)"
      @edit-text="editing = $event"
      @preview-image="previewingImage = $event"
      @set-diff-base="onSetDiffBase"
      @compare-diff="onCompareDiff"
      @clear-diff-base="diffBase = undefined"
      @notify="emit('notify', $event)"
      @run-command="emit('runCommand', $event)"
    />
    </div>
    <MonitorPanel
      v-if="panel === 'metrics' && shown"
      :id="shown.id"
      :host-label="label(shown)"
      :active="true"
      @notify="emit('notify', $event)"
      @run-command="emit('runCommand', $event)"
    />
    <TunnelPanel
      v-if="panel === 'tunnels' && shown"
      :id="shown.id"
      :active="panel === 'tunnels'"
      @notify="emit('notify', $event)"
    />
  </div>
  <RemoteTextDialog
    v-if="editing"
    :file="editing"
    :connected="editingConnected"
    @close="editing = undefined"
    @saved="onSaved"
    @notify="emit('notify', $event)"
  />
  <RemoteImageDialog
    v-if="previewingImage"
    :file="previewingImage"
    @close="previewingImage = undefined"
    @download="(name) => { fileRefs.get(previewingImage!.id)?.downloadFile?.(name); previewingImage = undefined }"
  />
  <RemoteDiffDialog
    v-if="diffPair"
    :left="diffPair.left"
    :right="diffPair.right"
    @close="diffPair = undefined"
    @notify="emit('notify', $event)"
  />
</template>
<style scoped>
.file-panes { display:flex; min-height:0; flex:1; gap:1px; }
.dock {
  position: relative;
  max-width: 100%;
  flex: none;
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  border-left: 1px solid var(--line);
  background: var(--card);
  z-index: 5;
}
.dock-handle {
  position: absolute;
  inset-block: 0;
  inset-inline-start: -4px;
  inline-size: 8px;
  cursor: col-resize;
  touch-action: pan-y;
  z-index: 6;
}
.dock-handle::after {
  content: '';
  position: absolute;
  inset-block: 0;
  inset-inline-start: 3px;
  inline-size: 2px;
  background: transparent;
  transition: background 0.14s;
}
.dock-handle:hover::after,
.dock-handle:focus-visible::after,
.dock-handle.dragging::after {
  background: var(--accent);
}
.dock-handle:focus-visible {
  outline: 2px solid var(--blue);
  outline-offset: -2px;
}
.dock-tabs {
  container-type: inline-size;
  padding: 6px;
  gap: 4px;
  border-bottom: 1px solid var(--line);
}
.dock-tabs button:not(.icon) {
  padding: 6px 10px;
  font-size: 12px;
}
.sftp-strip {
  padding: 4px 8px;
  gap: 6px;
  border-bottom: 1px solid var(--line);
  background: var(--page);
}
.strip-btn {
  padding: 3px 8px;
  font-size: 11.5px;
  color: var(--muted);
  gap: 4px;
  border-radius: 6px;
}
.strip-btn[aria-pressed='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
@container (max-width: 320px) {
  .dock-tabs button:not(.icon) { padding: 6px 4px; gap: 4px; }
  .dock-tabs button:not(.icon) svg { width: 14px; height: 14px; }
  .dock-tabs button.icon { width: 24px; }
}
.chosen {
  color: var(--blue);
  background: var(--soft);
}
.icon {
  margin-left: auto;
}
@container (min-width: 488px) {
  .dock:not(.dual) { max-width: calc(100cqw - 220px); }
}
@container (max-width: 620px) {
  .dock.dual { position: absolute; inset: 0 0 0 auto; max-width: 90cqw; }
}
@container (width < 488px) {
  .dock {
    position: absolute;
    right: 0;
    top: 0;
    bottom: 0;
    max-width: 90cqw;
    box-shadow: -14px 0 28px #0002;
  }
}
</style>
