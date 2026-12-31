<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import {
  CheckSquare,
  FolderGit2,
  FolderOpen,
  GitCompare,
  History,
  RefreshCw,
  RotateCcw,
  Square,
  UploadCloud,
} from 'lucide-vue-next'
import Modal from './Modal.vue'
import { askConfirm } from './useConfirm'

interface SyncEntry {
  relPath: string
  status: 'add' | 'modify' | 'same' | 'remote_only'
  localSize?: number
  remoteSize?: number
  localMtime?: number
  remoteMtime?: number
}
interface SyncPreview {
  remoteDir: string
  localDir: string
  entries: SyncEntry[]
  addCount: number
  modifyCount: number
  sameCount: number
  remoteOnlyCount: number
  uploadBytes: number
  skippedBytes: number
}
interface SyncSnapshot {
  id: string
  createdAt: number
  remoteDir: string
  backedUp: string[]
  added: string[]
}
interface SyncOutcome {
  uploadedFiles: number
  uploadedBytes: number
  snapshotId?: string
}
interface RollbackOutcome {
  restoredFiles: number
  removedFiles: number
}
interface Progress {
  done: number
  total: number
  currentFile?: string
  filesDone?: number
  filesTotal?: number
}

const props = defineProps<{ id: string; remoteDir: string; hostLabel?: string }>()
const emit = defineEmits<{ close: []; done: [message: string] }>()

const tab = shallowRef<'deploy' | 'compare' | 'rollback'>('deploy')
const localDir = shallowRef('')
const preview = shallowRef<SyncPreview>()
const selected = ref<string[]>([])
const filter = shallowRef<'all' | 'diff' | 'add' | 'modify' | 'remote_only' | 'same'>('diff')
const webAssets = shallowRef(false)
const backupBefore = shallowRef(true)
const removeAddedOnRollback = shallowRef(false)
const loading = shallowRef(false)
const syncing = shallowRef(false)
const progress = shallowRef<Progress>()
const error = shallowRef('')
const snapshots = shallowRef<SyncSnapshot[]>([])
const snapshotsLoading = shallowRef(false)

function formatBytes(n?: number) {
  if (n == null) return '—'
  const units = ['B', 'KiB', 'MiB', 'GiB']
  let v = n
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(i && v < 10 ? 1 : 0)} ${units[i]}`
}
function formatTime(sec?: number) {
  if (!sec) return '—'
  const d = new Date(sec * 1000)
  return d.toLocaleString('zh-CN', { hour12: false })
}

const uploadableEntries = computed(() =>
  (preview.value?.entries ?? []).filter((e) => e.status === 'add' || e.status === 'modify'),
)
const selectedBytes = computed(() => {
  const set = new Set(selected.value)
  return uploadableEntries.value.reduce((acc, e) => (set.has(e.relPath) ? acc + (e.localSize ?? 0) : acc), 0)
})
const compareEntries = computed(() => {
  const all = preview.value?.entries ?? []
  if (filter.value === 'all') return all
  if (filter.value === 'diff') return all.filter((e) => e.status !== 'same')
  return all.filter((e) => e.status === filter.value)
})

async function pickLocalFolder() {
  if (loading.value || syncing.value) return
  error.value = ''
  try {
    const picked = await invoke<string[]>('sftp_pick_upload', { folder: true })
    if (!picked.length) return
    localDir.value = picked[0]
    webAssets.value = /(?:^|[\\/])(?:dist|build|out|public)[\\/]?$/i.test(picked[0])
    await scanPreview()
  } catch (e) {
    error.value = String(e)
  }
}

async function scanPreview() {
  if (!localDir.value || loading.value || syncing.value) return
  loading.value = true
  error.value = ''
  try {
    const data = await invoke<SyncPreview>('sftp_sync_preview', {
      id: props.id,
      remoteDir: props.remoteDir,
      localDir: localDir.value,
    })
    preview.value = data
    selected.value = data.entries
      .filter((e) => e.status === 'add' || e.status === 'modify')
      .map((e) => e.relPath)
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function loadSnapshots() {
  snapshotsLoading.value = true
  try {
    snapshots.value = await invoke<SyncSnapshot[]>('sftp_sync_snapshots', {
      id: props.id,
      remoteDir: props.remoteDir,
    })
  } catch (e) {
    error.value = String(e)
  } finally {
    snapshotsLoading.value = false
  }
}

onMounted(() => {
  void loadSnapshots()
})

function togglePath(rel: string) {
  const idx = selected.value.indexOf(rel)
  if (idx >= 0) selected.value.splice(idx, 1)
  else selected.value.push(rel)
}

function selectAllUploadable(checked: boolean) {
  selected.value = checked ? uploadableEntries.value.map((e) => e.relPath) : []
}

async function applySync() {
  if (!localDir.value || !selected.value.length || syncing.value) return
  syncing.value = true
  error.value = ''
  progress.value = { done: 0, total: selectedBytes.value, filesDone: 0, filesTotal: selected.value.length }
  const channel = new Channel<Progress>()
  channel.onmessage = (val) => {
    progress.value = val
  }
  try {
    const res = await invoke<SyncOutcome>('sftp_sync_apply', {
      id: props.id,
      remoteDir: props.remoteDir,
      localDir: localDir.value,
      relPaths: selected.value,
      webAssets: webAssets.value,
      backup: backupBefore.value,
      taskId: crypto.randomUUID(),
      progress: channel,
    })
    const snapHint = res.snapshotId ? ` · 已建回滚快照 ${res.snapshotId}` : ''
    await loadSnapshots()
    emit('done', `增量同步完成：上传 ${res.uploadedFiles} 个文件 (${formatBytes(res.uploadedBytes)})${snapHint}`)
  } catch (e) {
    error.value = String(e)
  } finally {
    syncing.value = false
  }
}

async function runRollback(snap: SyncSnapshot) {
  if (syncing.value) return
  const ok = await askConfirm({
    title: '快速回滚部署版本',
    message: `确定将 ${props.remoteDir} 回滚至快照 ${snap.id}？将恢复 ${snap.backedUp.length} 个被覆盖的原文件${removeAddedOnRollback.value && snap.added.length ? `，并移除本次新增的 ${snap.added.length} 个文件` : ''}。`,
    confirmText: '确认回滚',
    danger: true,
  })
  if (!ok) return
  syncing.value = true
  error.value = ''
  try {
    const res = await invoke<RollbackOutcome>('sftp_sync_rollback', {
      id: props.id,
      remoteDir: props.remoteDir,
      snapshotId: snap.id,
      removeAdded: removeAddedOnRollback.value,
    })
    emit('done', `快速回滚成功：已恢复 ${res.restoredFiles} 个文件${res.removedFiles ? `，移除 ${res.removedFiles} 个新增文件` : ''}`)
  } catch (e) {
    error.value = String(e)
  } finally {
    syncing.value = false
  }
}

const statusLabel: Record<SyncEntry['status'], string> = {
  add: '新增',
  modify: '修改',
  same: '一致',
  remote_only: '仅远端',
}
</script>

<template>
  <Modal
    class="sync-modal"
    :title="`增量同步与部署预览 · ${hostLabel || '远端主机'}`"
    :busy="syncing"
    @close="emit('close')"
  >
    <template #icon><FolderGit2 class="hero-icon" /></template>

    <div class="sync-tabs" role="tablist">
      <button type="button" role="tab" :aria-selected="tab === 'deploy'" @click="tab = 'deploy'">
        <UploadCloud :size="14" />部署预览 / 增量同步
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'compare'" @click="tab = 'compare'">
        <GitCompare :size="14" />目录对比
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'rollback'"
        @click="tab = 'rollback'; void loadSnapshots()"
      >
        <History :size="14" />快速回滚 ({{ snapshots.length }})
      </button>
    </div>

    <div class="target-bar between">
      <div class="clip">
        <small>远端目录：</small><code class="remote-path">{{ remoteDir }}</code>
      </div>
      <div class="row" v-if="tab !== 'rollback'">
        <button type="button" class="secondary mini" :disabled="loading || syncing" @click="pickLocalFolder">
          <FolderOpen :size="14" />{{ localDir ? '更换本地目录' : '选择本地目录' }}
        </button>
        <button
          v-if="localDir"
          type="button"
          class="icon"
          title="重新扫描对比"
          :disabled="loading || syncing"
          @click="scanPreview"
        >
          <RefreshCw :size="14" />
        </button>
      </div>
    </div>

    <div v-if="localDir && tab !== 'rollback'" class="local-bar clip">
      <small>本地目录：</small><code>{{ localDir }}</code>
    </div>

    <template v-if="tab === 'deploy'">
      <p v-if="!localDir && !loading" class="empty-tip">
        请选择本地项目/构建目录（如 <code>dist</code>），NovaShell 将与远端目录逐项比对，只上传新增与变更文件，绝不默认删除远端已有文件。
      </p>
      <p v-else-if="loading" class="empty-tip">正在并行扫描本地与远端目录差异…</p>
      <template v-else-if="preview">
        <div class="summary-grid">
          <div class="stat-box add"><small>待新增</small><strong>{{ preview.addCount }}</strong></div>
          <div class="stat-box modify"><small>待更新</small><strong>{{ preview.modifyCount }}</strong></div>
          <div class="stat-box same"><small>跳过一致</small><strong>{{ preview.sameCount }}</strong></div>
          <div class="stat-box remote"><small>仅远端保留</small><strong>{{ preview.remoteOnlyCount }}</strong></div>
        </div>
        <div class="between opts-row">
          <div class="row">
            <button
              type="button"
              class="secondary mini"
              :disabled="!uploadableEntries.length || syncing"
              @click="selectAllUploadable(selected.length < uploadableEntries.length)"
            >
              <CheckSquare v-if="selected.length === uploadableEntries.length && uploadableEntries.length" :size="13" />
              <Square v-else :size="13" />
              {{ selected.length === uploadableEntries.length ? '取消全选' : '全选待同步' }}
            </button>
            <small>预计传输 {{ formatBytes(selectedBytes) }}（跳过 {{ formatBytes(preview.skippedBytes) }}）</small>
          </div>
          <div class="row check-group">
            <label class="check"><input type="checkbox" v-model="backupBefore" :disabled="syncing" />覆盖前自动备份（支持回滚）</label>
            <label class="check"><input type="checkbox" v-model="webAssets" :disabled="syncing" />站点只读权限 (0644/0755)</label>
          </div>
        </div>

        <div class="diff-list">
          <label v-for="item in uploadableEntries" :key="item.relPath" class="diff-row">
            <input
              type="checkbox"
              :checked="selected.includes(item.relPath)"
              :disabled="syncing"
              @change="togglePath(item.relPath)"
            />
            <span class="tag" :class="item.status">{{ statusLabel[item.status] }}</span>
            <code class="clip fill" :title="item.relPath">{{ item.relPath }}</code>
            <small class="size-col">{{ formatBytes(item.localSize) }}</small>
          </label>
          <p v-if="!uploadableEntries.length" class="empty-tip">本地与远端文件完全一致，无需上传。</p>
        </div>

        <div v-if="syncing && progress" class="sync-progress">
          <div class="between">
            <small class="clip">正在同步 {{ progress.currentFile || '…' }} ({{ progress.filesDone ?? 0 }}/{{ progress.filesTotal ?? 0 }})</small>
            <small>{{ progress.total ? Math.min(100, Math.round((progress.done * 100) / progress.total)) : 0 }}%</small>
          </div>
          <div class="bar"><div class="bar-fill" :style="{ width: (progress.total ? Math.min(100, (progress.done * 100) / progress.total) : 0) + '%' }" /></div>
        </div>

        <div class="actions">
          <button type="button" class="secondary" :disabled="syncing" @click="emit('close')">关闭</button>
          <button type="button" class="primary" :disabled="syncing || !selected.length" @click="applySync">
            <UploadCloud :size="15" />{{ syncing ? '同步中…' : `开始增量同步 (${selected.length} 项)` }}
          </button>
        </div>
      </template>
    </template>

    <template v-else-if="tab === 'compare'">
      <p v-if="!preview" class="empty-tip">请先选择本地目录以查看左右目录逐项对比。</p>
      <template v-else>
        <div class="row filter-pills">
          <button type="button" class="pill" :class="{ active: filter === 'diff' }" @click="filter = 'diff'">仅差异 ({{ preview.addCount + preview.modifyCount + preview.remoteOnlyCount }})</button>
          <button type="button" class="pill" :class="{ active: filter === 'add' }" @click="filter = 'add'">仅本地 ({{ preview.addCount }})</button>
          <button type="button" class="pill" :class="{ active: filter === 'modify' }" @click="filter = 'modify'">有变更 ({{ preview.modifyCount }})</button>
          <button type="button" class="pill" :class="{ active: filter === 'remote_only' }" @click="filter = 'remote_only'">仅远端 ({{ preview.remoteOnlyCount }})</button>
          <button type="button" class="pill" :class="{ active: filter === 'same' }" @click="filter = 'same'">已一致 ({{ preview.sameCount }})</button>
          <button type="button" class="pill" :class="{ active: filter === 'all' }" @click="filter = 'all'">全部 ({{ preview.entries.length }})</button>
        </div>
        <div class="compare-table">
          <div class="cmp-head"><span>状态</span><span>相对路径</span><span>本地大小</span><span>远端大小</span><span>本地修改时间</span></div>
          <div v-for="item in compareEntries.slice(0, 500)" :key="item.relPath" class="cmp-row">
            <span class="tag" :class="item.status">{{ statusLabel[item.status] }}</span>
            <code class="clip" :title="item.relPath">{{ item.relPath }}</code>
            <small>{{ formatBytes(item.localSize) }}</small>
            <small>{{ formatBytes(item.remoteSize) }}</small>
            <small class="clip">{{ formatTime(item.localMtime) }}</small>
          </div>
          <p v-if="!compareEntries.length" class="empty-tip">当前筛选条件下无差异项。</p>
        </div>
      </template>
    </template>

    <template v-else>
      <div class="between">
        <label class="check">
          <input type="checkbox" v-model="removeAddedOnRollback" :disabled="syncing" />回滚时同时移除该次部署新增的文件
        </label>
        <button type="button" class="secondary mini" :disabled="snapshotsLoading" @click="loadSnapshots">
          <RefreshCw :size="13" />刷新快照
        </button>
      </div>
      <div class="snap-list">
        <p v-if="snapshotsLoading" class="empty-tip">正在读取远端快照…</p>
        <p v-else-if="!snapshots.length" class="empty-tip">当前目录暂无部署回滚快照。在增量同步时勾选「覆盖前自动备份」即可自动生成。</p>
        <div v-for="snap in snapshots" :key="snap.id" class="snap-row between">
          <div class="clip">
            <div class="row">
              <strong>{{ snap.id }}</strong>
              <small>{{ new Date(snap.createdAt).toLocaleString('zh-CN', { hour12: false }) }}</small>
            </div>
            <small class="muted">备份旧文件 {{ snap.backedUp.length }} 个 · 本次新增 {{ snap.added.length }} 个</small>
          </div>
          <button type="button" class="secondary danger mini" :disabled="syncing" @click="runRollback(snap)">
            <RotateCcw :size="13" />回滚到此版本
          </button>
        </div>
      </div>
    </template>

    <p v-if="error" class="error" role="alert">{{ error }}</p>
  </Modal>
</template>

<style scoped>
.sync-modal { width: min(820px, 95vw); }
.sync-tabs {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 4px;
  padding: 4px;
  border-radius: 9px;
  background: var(--page);
  margin-bottom: 12px;
}
.sync-tabs button { padding: 6px 8px; font-size: 12.5px; color: var(--muted); }
.sync-tabs button[aria-selected='true'] { background: var(--card); color: var(--blue); font-weight: 600; }
.target-bar { padding: 8px 10px; border-radius: 8px; background: var(--page); border: 1px solid var(--line); margin-bottom: 6px; }
.local-bar { padding: 4px 10px 8px; font-size: 12px; color: var(--sub); }
.remote-path { color: var(--blue); font-size: 12px; }
.mini { padding: 4px 9px; font-size: 12px; }
.summary-grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; margin-bottom: 10px; }
.stat-box { padding: 8px 10px; border-radius: 8px; border: 1px solid var(--line); background: var(--page); display: grid; gap: 2px; }
.stat-box strong { font: 700 18px var(--mono); }
.stat-box.add strong { color: var(--green); }
.stat-box.modify strong { color: var(--warn); }
.stat-box.remote strong { color: var(--blue); }
.opts-row { flex-wrap: wrap; gap: 8px; margin-bottom: 8px; }
.check-group { flex-wrap: wrap; gap: 12px; }
.diff-list, .compare-table, .snap-list {
  max-height: 290px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--field);
}
.diff-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  border-bottom: 1px solid var(--line);
  cursor: pointer;
}
.diff-row:last-child { border-bottom: none; }
.tag {
  font-size: 10.5px;
  font-weight: 600;
  padding: 1px 6px;
  border-radius: 99px;
  flex: none;
}
.tag.add { background: color-mix(in srgb, var(--green) 16%, transparent); color: var(--green); }
.tag.modify { background: color-mix(in srgb, var(--warn) 16%, transparent); color: var(--warn); }
.tag.remote_only { background: color-mix(in srgb, var(--blue) 14%, transparent); color: var(--blue); }
.tag.same { background: var(--hover); color: var(--muted); }
.size-col { font-family: var(--mono); color: var(--muted); flex: none; }
.sync-progress { margin-top: 10px; display: grid; gap: 5px; }
.bar { height: 6px; border-radius: 99px; background: var(--line); overflow: hidden; }
.bar-fill { height: 100%; background: var(--accent); transition: width 0.14s; }
.filter-pills { flex-wrap: wrap; gap: 6px; margin-bottom: 8px; }
.pill { font-size: 11.5px; padding: 3px 9px; border-radius: 99px; background: var(--page); border: 1px solid var(--line); color: var(--muted); }
.pill.active { background: var(--soft); color: var(--blue); border-color: var(--accent); font-weight: 600; }
.cmp-head, .cmp-row {
  display: grid;
  grid-template-columns: 64px minmax(0, 1fr) 76px 76px 136px;
  gap: 8px;
  align-items: center;
  padding: 6px 10px;
  border-bottom: 1px solid var(--line);
}
.cmp-head { font-size: 11.5px; font-weight: 600; color: var(--muted); background: var(--side); position: sticky; top: 0; }
.snap-row { padding: 10px 12px; border-bottom: 1px solid var(--line); gap: 10px; }
.snap-row:last-child { border-bottom: none; }
.empty-tip { padding: 18px 14px; text-align: center; font-size: 12.5px; color: var(--muted); }
</style>
