<script setup lang="ts">
import { computed, ref, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  AlertTriangle,
  BookmarkPlus,
  CheckCircle2,
  Download,
  Loader2,
  Play,
  TerminalSquare,
  X,
  XCircle,
} from 'lucide-vue-next'
import { askConfirm } from './useConfirm'
import { detectDangerousCommand } from './safety'
import Modal from './Modal.vue'
import { endpoint, key, label, vaulted, type Host, type Tab } from './model'

interface BatchResult {
  label: string
  endpoint: string
  ok: boolean
  exitCode?: number
  stdout: string
  stderr: string
  durationMs: number
  error?: string
}
interface SavedPlan {
  label: string
  cmd: string
}

const props = defineProps<{ hosts: Host[]; tabs: Tab[] }>()
const emit = defineEmits<{ close: []; notify: [text: string] }>()

const defaultPresets: SavedPlan[] = [
  { label: '磁盘空间', cmd: 'df -h' },
  { label: '内存使用', cmd: 'free -h' },
  { label: '系统负载', cmd: 'uptime' },
  { label: '监听端口', cmd: 'ss -tulpn' },
  { label: '发行版本', cmd: 'cat /etc/os-release | grep PRETTY_NAME' },
]

const customPlans = shallowRef<SavedPlan[]>(
  (() => {
    try {
      const raw = JSON.parse(localStorage.getItem('batchPlans') ?? '[]')
      return Array.isArray(raw)
        ? raw.filter((p): p is SavedPlan => !!p && typeof p.label === 'string' && typeof p.cmd === 'string')
        : []
    } catch {
      return []
    }
  })(),
)

function saveCurrentPlan() {
  const cmd = command.value.trim()
  if (!cmd) return
  const title = cmd.split(/\s+/).slice(0, 2).join(' ').slice(0, 20) || '巡检方案'
  const next = [{ label: title, cmd }, ...customPlans.value.filter((p) => p.cmd !== cmd)].slice(0, 12)
  customPlans.value = next
  try {
    localStorage.setItem('batchPlans', JSON.stringify(next))
  } catch {}
  emit('notify', `已保存巡检方案「${title}」`)
}

function removePlan(cmd: string) {
  customPlans.value = customPlans.value.filter((p) => p.cmd !== cmd)
  try {
    localStorage.setItem('batchPlans', JSON.stringify(customPlans.value))
  } catch {}
}

const readyNativeTabs = computed(() => props.tabs.filter((t) => t.native && t.state === 'ready'))
const candidates = computed(() => {
  const map = new Map<string, { id: string; host: Host; sessionId?: string; connected: boolean }>()
  for (const t of readyNativeTabs.value) {
    const k = key(t)
    map.set(k, { id: k, host: t, sessionId: t.id, connected: true })
  }
  for (const h of props.hosts) {
    if (!h.native) continue
    const k = key(h)
    if (!map.has(k) && vaulted(h)) {
      map.set(k, { id: k, host: h, connected: false })
    }
  }
  return [...map.values()]
})
const groupOptions = computed(() => [
  ...new Set(candidates.value.map((c) => c.host.group || '未分组')),
])

function selectGroup(group: string) {
  const ids = candidates.value.filter((c) => (c.host.group || '未分组') === group).map((c) => c.id)
  selected.value = ids
}

const selected = ref<string[]>([])
const stop = shallowRef(false)
const batchSize = shallowRef(4)
const command = shallowRef('df -h')
const timeoutSec = shallowRef(15)
const running = shallowRef(false)
const error = shallowRef('')
const results = shallowRef<BatchResult[]>([])
const onlyDiffOrFail = shallowRef(false)

const okCount = computed(() => results.value.filter((r) => r.ok).length)

// Compute majority stdout baseline across succeeded hosts so divergent hosts stand out immediately.
const baselineOut = computed(() => {
  const okItems = results.value.filter((r) => r.ok)
  if (okItems.length < 2) return null
  const freq = new Map<string, number>()
  for (const r of okItems) {
    const norm = r.stdout.trim()
    freq.set(norm, (freq.get(norm) ?? 0) + 1)
  }
  if (freq.size <= 1) return null
  let best = ''
  let bestCount = -1
  for (const [text, count] of freq) {
    if (count > bestCount) {
      bestCount = count
      best = text
    }
  }
  return bestCount > okItems.length / 2 ? best : null
})

const annotatedResults = computed(() =>
  results.value.map((r) => ({
    ...r,
    differs: r.ok && baselineOut.value !== null && r.stdout.trim() !== baselineOut.value,
  })),
)
const diffCount = computed(() => annotatedResults.value.filter((r) => r.differs).length)
const visibleResults = computed(() =>
  onlyDiffOrFail.value
    ? annotatedResults.value.filter((r) => !r.ok || r.differs)
    : annotatedResults.value,
)

async function executeBatch() {
  if (running.value) return
  const targets = candidates.value
    .filter((c) => selected.value.includes(c.id))
    .map((c) => ({
      label: label(c.host),
      host: c.host.host,
      port: c.host.port,
      user: c.host.user,
      jump: c.host.jump || null,
      sessionId: c.sessionId || null,
    }))
  if (!targets.length) {
    error.value = '请至少选择一台已连接或已保存密码的原生 SSH 主机'
    return
  }
  if (!command.value.trim()) {
    error.value = '请输入要批量执行的巡检命令'
    return
  }
  if (targets.length > 50) {
    error.value = '单次最多选择 50 台主机'
    return
  }
  const cmd = command.value.trim()
  const risk = detectDangerousCommand(cmd)
  const hosts = candidates.value.filter(c => selected.value.includes(c.id))
  const production = hosts.some(c => c.host.env === 'prod')
  const staged = !!risk || production
  if ((staged || targets.length > 1) && !(await askConfirm({
    title: production ? '确认生产环境批量执行' : '确认批量执行',
    message: [risk?.reason, '共 ' + targets.length + ' 台', staged && targets.length > 1 ? '先试第一台，确认后继续' : ''].filter(Boolean).join(' · '),
    detail: [cmd, ...hosts.map(c => (c.host.env === 'prod' ? '【生产】' : '') + endpoint(c.host))].join('\n'),
    danger: staged,
    confirmText: '确认执行',
  }))) return
  running.value = true
  stop.value = false
  error.value = ''
  results.value = []
  onlyDiffOrFail.value = false
  try {
    while (targets.length && !stop.value) {
      const trial = staged && !results.value.length && targets.length > 1
      const group = targets.splice(0, trial ? 1 : batchSize.value)
      const chunk = await invoke<BatchResult[]>('batch_exec', {
        targets: group, command: cmd, timeoutSec: timeoutSec.value,
      })
      results.value = [...results.value, ...chunk]
      if (chunk.some(r => !r.ok) && targets.length) {
        error.value = '发现异常，已停止。剩余 ' + targets.length + ' 台未执行'
        break
      }
      if (trial && !stop.value && !(await askConfirm({
        title: '首台执行成功', message: '继续执行剩余 ' + targets.length + ' 台？',
        detail: chunk[0].stdout || chunk[0].stderr || '无输出', confirmText: '继续执行', danger: true,
      }))) stop.value = true
    }
    if (stop.value && targets.length) error.value = '已停止，剩余 ' + targets.length + ' 台未执行'
  } catch (e) {
    error.value = String(e)
  } finally {
    running.value = false
  }
}

function resultStatus(r: BatchResult) {
  if (r.error?.includes('超时')) return '超时'
  if (!r.error && r.exitCode == null) return '状态未知'
  return r.ok ? '成功' : '失败'
}
async function exportReport() {
  if (!results.value.length) return
  const lines = annotatedResults.value.map(
    (r) =>
      `=== ${r.label} (${r.endpoint}) | ${r.ok ? (r.differs ? 'DIFF' : 'OK') : resultStatus(r)} | ${r.durationMs}ms ===\n${
        r.error ? 'ERROR: ' + r.error : [r.stdout, r.stderr].filter(Boolean).join('\n')
      }\n`,
  )
  try {
    if (await invoke<boolean>('export_text', { kind: 'scrollback', data: lines.join('\r\n') })) {
      emit('notify', '已导出批量巡检报告')
    }
  } catch (e) {
    emit('notify', String(e))
  }
}
</script>

<template>
  <Modal class="batch-modal" title="多机批量巡检执行" :busy="running" @close="emit('close')">
    <template #icon><TerminalSquare class="hero-icon" /></template>

    <p class="batch-desc">
      最多 8 并发执行运维巡检命令，优先复用当前已连接会话，并自动对多机输出执行一致性差异高亮。
    </p>

    <div class="section-head between">
      <strong>选择目标主机 ({{ selected.length }} / {{ candidates.length }})</strong>
      <div class="row group-selects" :inert="running">
        <button
          v-for="g in groupOptions"
          :key="g"
          type="button"
          class="link-btn"
          :title="`仅选择分组「${g}」的主机`"
          @click="selectGroup(g)"
        >
          {{ g }}
        </button>
        <button type="button" class="link-btn" @click="selected = candidates.map((c) => c.id)">全选</button>
        <button type="button" class="link-btn" @click="selected = []">清空</button>
      </div>
    </div>

    <div v-if="!candidates.length" class="batch-empty">
      暂无可用目标：请先连接至少一台原生 SSH 主机，或在主机配置中保存密码。
    </div>
    <div v-else class="host-checks">
      <label
        v-for="c in candidates"
        :key="c.id"
        class="host-pill"
        :class="{ checked: selected.includes(c.id) }"
      >
        <input type="checkbox" v-model="selected" :value="c.id" :disabled="running" />
        <i :class="c.connected ? 'online' : 'vault'" />
        <span class="host-pill-info">
          <span class="clip host-pill-name">
            <span v-if="c.host.env === 'prod'" class="prod-tag">生产</span>{{ label(c.host) }}
          </span>
          <small class="clip host-pill-ep">{{ endpoint(c.host) }}</small>
        </span>
      </label>
    </div>

    <div class="preset-row row">
      <button
        v-for="p in defaultPresets"
        :key="p.label"
        type="button"
        class="preset-chip"
        :disabled="running"
        @click="command = p.cmd"
      >
        {{ p.label }}
      </button>
      <span v-for="p in customPlans" :key="p.cmd" class="preset-chip custom-chip row">
        <button type="button" class="chip-use" :disabled="running" @click="command = p.cmd">
          {{ p.label }}
        </button>
        <button type="button" class="chip-del" title="删除方案" @click="removePlan(p.cmd)"><X :size="11" /></button>
      </span>
    </div>

    <form class="cmd-wrap" @submit.prevent="executeBatch">
      <div class="row cmd-line">
        <input
          v-model="command"
          :disabled="running"
          placeholder="输入要并发执行的 Linux 命令，如 df -h"
          aria-label="批量巡检命令"
          spellcheck="false"
        />
        <button
          type="button"
          class="secondary"
          title="保存当前命令为常用巡检方案"
          :disabled="running || !command.trim()"
          @click="saveCurrentPlan"
        >
          <BookmarkPlus :size="15" />
        </button>
        <button class="primary" :disabled="running || !selected.length || !command.trim()">
          <Loader2 v-if="running" class="spin" :size="15" /><Play v-else :size="15" />
          {{ running ? '执行中…' : '并发执行' }}
        </button>
      </div>
      <div class="row exec-opts">
        <div class="seg-group row" role="group" aria-label="每批并发台数">
          <span class="seg-label">并发</span>
          <button
            v-for="size in [1, 2, 4, 8]"
            :key="size"
            type="button"
            class="seg-btn"
            :aria-pressed="batchSize === size"
            :disabled="running"
            @click="batchSize = size"
          >
            {{ size }} 台
          </button>
        </div>
        <div class="seg-group row" role="group" aria-label="单机超时时间">
          <span class="seg-label">超时</span>
          <button
            v-for="sec in [10, 15, 30, 60]"
            :key="sec"
            type="button"
            class="seg-btn"
            :aria-pressed="timeoutSec === sec"
            :disabled="running"
            @click="timeoutSec = sec"
          >
            {{ sec }}s
          </button>
        </div>
      </div>
    </form>
    <button v-if="running" class="secondary" :disabled="stop" @click="stop = true">{{ stop ? '等待当前批次结束' : '停止后续批次' }}</button>

    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <div v-if="results.length" class="results-wrap">
      <div class="between results-head">
        <span class="row">
          <span>成功 {{ okCount }} / 异常 {{ results.length - okCount }}</span>
          <span v-if="diffCount" class="diff-badge row">
            <AlertTriangle :size="13" />{{ diffCount }} 台输出与基线存在差异
          </span>
        </span>
        <div class="row">
          <label v-if="diffCount || results.length > okCount" class="check diff-check">
            <input type="checkbox" v-model="onlyDiffOrFail" />仅看差异/失败
          </label>
          <button type="button" class="secondary mini-btn" @click="exportReport">
            <Download :size="14" />导出报告
          </button>
        </div>
      </div>
      <div class="results-list">
        <article
          v-for="r in visibleResults"
          :key="r.endpoint"
          class="result-card"
          :class="{ fail: !r.ok, diff: r.differs }"
        >
          <div class="between result-meta">
            <span class="row">
              <CheckCircle2 v-if="r.ok && !r.differs" :size="15" class="ok-ico" />
              <AlertTriangle v-else-if="r.differs" :size="15" class="diff-ico" />
              <XCircle v-else :size="15" class="fail-ico" />
              <strong>{{ r.label }}</strong>
              <code>{{ r.endpoint }}</code>
              <span v-if="r.differs" class="diff-tag">输出有差异</span>
            </span>
            <small>{{ resultStatus(r) }} · {{ r.durationMs }} ms<template v-if="r.exitCode != null"> · exit {{ r.exitCode }}</template></small>
          </div>
          <pre v-if="r.error" class="out err-out">{{ r.error }}</pre>
          <pre v-else class="out">{{ ([r.stdout, r.stderr].filter(Boolean).join('\n') || '（无输出）').trimEnd() }}</pre>
        </article>
      </div>
    </div>
  </Modal>
</template>

<style scoped>
.batch-modal {
  width: min(840px, 95vw);
}
.batch-desc {
  font-size: 12.5px;
  margin-bottom: 12px;
}
.section-head {
  margin-bottom: 6px;
  font-size: 12.5px;
  gap: 8px;
}
.group-selects {
  flex-wrap: wrap;
  gap: 4px;
}
.link-btn {
  padding: 2px 6px;
  font-size: 12px;
  color: var(--blue);
}
.batch-empty {
  padding: 14px;
  border-radius: 8px;
  background: var(--page);
  border: 1px dashed var(--line);
  color: var(--muted);
  font-size: 12px;
  margin-bottom: 10px;
}
.host-checks {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(236px, 1fr));
  gap: 7px;
  max-height: 156px;
  overflow: auto;
  margin-bottom: 10px;
}
.host-pill {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 8px;
  background: var(--page);
  border: 1px solid var(--line);
  font-size: 12px;
  cursor: pointer;
  transition: border-color 0.14s ease, background 0.14s ease;
}
.host-pill:hover {
  border-color: var(--line-strong);
}
.host-pill.checked {
  border-color: color-mix(in srgb, var(--accent) 55%, var(--line));
  background: color-mix(in srgb, var(--soft) 65%, var(--card));
}
.host-pill-info {
  display: grid;
  gap: 1px;
  min-width: 0;
  flex: 1;
}
.host-pill-name {
  font-weight: 500;
  color: var(--ink);
}
.host-pill-ep {
  font-family: var(--mono);
  font-size: 11px;
  color: var(--muted);
}
.prod-tag {
  display: inline-block;
  margin-right: 4px;
  padding: 0 5px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 600;
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  color: var(--danger);
}
.host-pill i {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex: none;
}
.host-pill i.online {
  background: var(--green);
}
.host-pill i.vault {
  background: var(--blue);
}
.preset-row {
  flex-wrap: wrap;
  gap: 5px;
  margin-bottom: 8px;
}
.preset-chip {
  padding: 3px 8px;
  font-size: 11.5px;
  border-radius: 999px;
  background: var(--page);
  border: 1px solid var(--line);
  color: var(--sub);
}
.custom-chip {
  padding: 1px 4px 1px 8px;
  gap: 2px;
  border-color: color-mix(in srgb, var(--accent) 40%, var(--line));
}
.chip-use {
  padding: 2px 2px;
  font-size: 11.5px;
  color: var(--blue);
}
.chip-del {
  padding: 2px;
  color: var(--muted);
}
.cmd-wrap {
  display: grid;
  gap: 8px;
}
.cmd-line {
  gap: 6px;
}
.exec-opts {
  gap: 12px;
  flex-wrap: wrap;
}
.seg-group {
  gap: 2px;
  padding: 3px;
  border-radius: 8px;
  background: var(--page);
  border: 1px solid var(--line);
}
.seg-label {
  padding: 0 7px 0 5px;
  font-size: 11.5px;
  color: var(--muted);
  user-select: none;
}
.seg-btn {
  padding: 3px 9px;
  border-radius: 6px;
  font-size: 11.5px;
  color: var(--sub);
}
.seg-btn[aria-pressed='true'] {
  background: var(--card);
  color: var(--blue);
  font-weight: 600;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.08);
}
.results-wrap {
  margin-top: 14px;
  display: grid;
  gap: 8px;
}
.results-head {
  font-size: 12.5px;
  font-weight: 600;
  flex-wrap: wrap;
}
.diff-badge,
.diff-tag {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  background: color-mix(in srgb, #f59e0b 16%, transparent);
  color: #d97706;
  gap: 4px;
}
.diff-check {
  font-size: 12px;
  font-weight: 400;
}
.mini-btn {
  padding: 4px 9px;
  font-size: 12px;
}
.results-list {
  display: grid;
  gap: 8px;
  max-height: 36vh;
  overflow: auto;
}
.result-card {
  padding: 9px 11px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
  display: grid;
  gap: 6px;
}
.result-card.fail {
  border-color: color-mix(in srgb, var(--danger) 45%, var(--line));
}
.result-card.diff {
  border-color: color-mix(in srgb, #f59e0b 60%, var(--line));
}
.ok-ico {
  color: var(--green);
}
.diff-ico {
  color: #d97706;
}
.fail-ico {
  color: var(--danger);
}
.out {
  margin: 0;
  padding: 8px 10px;
  border-radius: 6px;
  background: var(--card);
  border: 1px solid var(--line);
  font-size: 12px;
  max-height: 150px;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-all;
}
.err-out {
  color: var(--danger);
}
.spin {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
