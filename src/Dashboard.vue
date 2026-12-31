<script setup lang="ts">
import { computed, onMounted, reactive, shallowRef, useTemplateRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import {
  Activity,
  ArrowRight,
  ArrowUpDown,
  BarChart3,
  CheckCircle2,
  ChevronRight,
  Clock,
  CodeXml,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Layers,
  Loader2,
  PlugZap,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  SquareTerminal,
  Star,
  Terminal,
  Wifi,
  WifiOff,
  X,
  XCircle,
} from 'lucide-vue-next'
import Horizon from './Horizon.vue'
import { formatShortTimestamp, useTransferHistory } from './useTransferHistory'
import {
  endpoint,
  hostColor,
  hostColorLabel,
  initial,
  key,
  label,
  profile,
  quickTarget,
  vaulted,
  type ConnectionStats,
  type ConnectionTestResult,
  type Host,
  type Tab,
  type ProbeResult,
  type Snippet,
  type WorkspaceScene,
} from './model'

const props = defineProps<{
  active: boolean
  hosts: Host[]
  snippets: Snippet[]
  recent: Host[]
  scenes?: WorkspaceScene[]
  stats: ConnectionStats
  sessions: (Tab & { slot: string })[]
}>()
const emit = defineEmits<{
  activate: [slot: string]
  connect: [h: Host, save?: boolean, oneTimePassword?: string]
  saveHost: [h: Host]
  configure: [h?: Host]
  choose: [key: 'transfer' | 'batch' | 'keys' | 'scenes']
  restoreScene: [scene: WorkspaceScene]
  commands: []
  copy: [command: string]
  clear: []
}>()

const { transferHistory } = useTransferHistory()
const transferState = { done: '完成', failed: '失败', cancelled: '已取消' }
const activeSessions = computed(() => props.sessions.filter(t => t.state === 'ready').length)
const sessionState = { ready: '已连接', starting: '连接中', ended: '已断开' }
const text = shallowRef('')
const error = shallowRef('')
const selectedIndex = shallowRef(0)
const choseMatch = shallowRef(false)
let quickRevision = 0
function invalidateQuickTest() {
  quickRevision++
  quickTestResult.value = undefined
  error.value = ''
}
const showQuickAdd = shallowRef(false)
const showQuickPass = shallowRef(false)
const quickBusy = shallowRef(false)
const quickTesting = shallowRef(false)
const quickRemember = shallowRef(true)
const quickTestResult = shallowRef<ConnectionTestResult>()
const quickPassInput = useTemplateRef<HTMLInputElement>('quickPassInput')
const quickDraft = reactive({ host: '', port: 22, user: 'root', name: '' })

const probes = shallowRef<Record<string, ProbeResult>>({})
const probing = shallowRef(false)
const tipsDismissed = shallowRef(
  (() => {
    try {
      return localStorage.getItem('novashell:tips-dismissed') === '1'
    } catch {
      return false
    }
  })(),
)
const tips = [
  { key: 'Ctrl+Click', text: '直达终端链接与远端路径' },
  { key: 'Ctrl+C/V', text: '有选区复制、无选区中断' },
  { key: 'Alt+1..4', text: '历史命令自动补全' },
  { key: '拖放目录', text: '整文件夹上传至 SFTP' },
]
function dismissTips() {
  tipsDismissed.value = true
  try {
    localStorage.setItem('novashell:tips-dismissed', '1')
  } catch {
    // ignore storage errors
  }
}
let lastProbeAt = 0

const matchedHosts = computed(() => {
  const q = text.value.trim().toLowerCase()
  if (!q) return []
  return props.hosts
    .filter((h) => [h.host, h.name, h.user, h.group, h.note, endpoint(h)].join(' ').toLowerCase().includes(q))
    .slice(0, 6)
})

const quickAccessHosts = computed(() => {
  const seen = new Set(props.sessions.map(t => key(t)))
  const result: { host: Host; kind: 'fav' | 'recent' }[] = []
  for (const h of props.hosts) {
    if (!h.favorite) continue
    const k = key(h)
    if (seen.has(k)) continue
    seen.add(k)
    result.push({ host: h, kind: 'fav' })
    if (result.length >= 4) return result
  }
  for (const h of props.recent) {
    if (h.local) continue
    const k = key(h)
    if (seen.has(k)) continue
    seen.add(k)
    result.push({ host: h, kind: 'recent' })
    if (result.length >= 4) break
  }
  return result
})

watch(text, () => {
  selectedIndex.value = 0
  choseMatch.value = false
  error.value = ''
})

function openQuickAdd(prefill?: Partial<Host>) {
  if (quickBusy.value) return
  closeQuickAdd()
  let host = prefill?.host ?? ''
  let port = prefill?.port ?? 22
  let user = prefill?.user || 'root'
  if (!host && text.value.trim()) {
    try {
      const parsed = quickTarget(text.value)
      host = parsed.host
      port = parsed.port
      if (parsed.user) user = parsed.user
    } catch {
      host = text.value.trim().replace(/^ssh(?:\s+|:\/\/)/i, '')
    }
  }
  quickDraft.host = host
  quickDraft.port = port || 22
  quickDraft.user = user || 'root'
  quickDraft.name = prefill?.name ?? ''
  quickTestResult.value = undefined
  showQuickAdd.value = true
}

function closeQuickAdd() {
  invalidateQuickTest()
  showQuickAdd.value = false
  quickTestResult.value = undefined
  if (quickPassInput.value) quickPassInput.value.value = ''
  showQuickPass.value = false
}

async function testQuickAdd() {
  if (quickTesting.value || quickBusy.value) return
  if (!profile({ ...initial(), ...quickDraft })) {
    error.value = '请检查主机地址、端口与用户名格式。'
    return
  }
  const revision = quickRevision
  quickTesting.value = true
  error.value = ''
  quickTestResult.value = undefined
  try {
    const pw = quickPassInput.value?.value ?? ''
    const result = await invoke<ConnectionTestResult>('test_connection', {
      host: quickDraft.host,
      port: Number(quickDraft.port),
      user: quickDraft.user || '',
      password: pw || null,
      identity: null,
      useVault: false,
    })
    if (revision === quickRevision) quickTestResult.value = result
  } catch (e) {
    if (revision !== quickRevision) return
    quickTestResult.value = {
      ok: false,
      latencyMs: 0,
      authenticated: false,
      message: String(e),
    }
  } finally {
    quickTesting.value = false
  }
}

async function submitQuickAdd(connectNow: boolean) {
  if (quickBusy.value || quickTesting.value) return
  error.value = ''
  const data = profile(
    {
      ...initial(),
      host: quickDraft.host.trim(),
      port: Number(quickDraft.port),
      user: quickDraft.user.trim(),
      name: quickDraft.name.trim(),
      native: true,
      saved: false,
    },
    true,
  )
  if (!data) {
    error.value = '请检查主机地址、端口与用户名格式。'
    return
  }
  const pw = quickPassInput.value?.value ?? ''
  if (props.hosts.some(h => key(h) === key(data))) {
    error.value = '该用户和主机已保存，请从主机列表连接或编辑，避免覆盖原配置。'
    return
  }
  if (!connectNow && pw && !quickRemember.value) {
    error.value = '未勾选记住密码，请清空密码后仅保存，或选择保存并连接。'
    return
  }
  const shouldStore = !!pw && quickRemember.value
  if (shouldStore) {
    quickBusy.value = true
    try {
      await invoke('save_password', {
        host: data.host,
        port: data.port,
        user: data.user,
        password: pw,
      })
      data.saved = true
    } catch (e) {
      error.value = String(e)
      quickBusy.value = false
      return
    }
    quickBusy.value = false
  }
  closeQuickAdd()
  text.value = ''
  if (connectNow) {
    emit('connect', data, true, !shouldStore && pw ? pw : undefined)
  } else {
    emit('saveHost', data)
  }
}

function go(advanced = false) {
  if (!text.value) {
    emit('configure')
    return
  }
  const explicit = /[@.:\[\]]|^ssh\s/i.test(text.value)
  if (!advanced && (!explicit || choseMatch.value) && matchedHosts.value.length && !showQuickAdd.value) {
    const exactOrFirst = matchedHosts.value[selectedIndex.value] ?? matchedHosts.value[0]
    if (exactOrFirst) {
      emit('connect', exactOrFirst)
      text.value = ''
      return
    }
  }
  try {
    const h = quickTarget(text.value)
    if (advanced) emit('configure', h)
    else if (!h.user) openQuickAdd(h)
    else {
      emit('connect', h)
      text.value = ''
    }
  } catch (e) {
    error.value = (e as Error).message
  }
}

function onSearchKeydown(e: KeyboardEvent) {
  if (!matchedHosts.value.length) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') choseMatch.value = true
  if (e.key === 'ArrowDown') {
    e.preventDefault()
    selectedIndex.value = (selectedIndex.value + 1) % matchedHosts.value.length
  } else if (e.key === 'ArrowUp') {
    e.preventDefault()
    selectedIndex.value = (selectedIndex.value - 1 + matchedHosts.value.length) % matchedHosts.value.length
  } else if (e.key === 'Escape') {
    text.value = ''
    closeQuickAdd()
  }
}

async function probeAll(force = false) {
  if (probing.value || !props.hosts.length || !isTauri()) return
  const now = Date.now()
  if (!force && now - lastProbeAt < 15_000) return
  probing.value = true
  lastProbeAt = now
  try {
    const results = await invoke<ProbeResult[]>('probe_hosts', {
      targets: props.hosts.map((h) => ({ key: key(h), host: h.host, port: h.port })),
    })
    const map: Record<string, ProbeResult> = {}
    for (const r of results) map[r.key] = r
    probes.value = map
  } catch {
    // Ignore when running outside desktop runtime
  } finally {
    probing.value = false
  }
}

const networkSummary = computed(() => {
  const list = props.hosts.map((h) => ({ host: h, probe: probes.value[key(h)] }))
  const online = list.filter((i) => i.probe?.online)
  const offline = list.filter((i) => i.probe && !i.probe.online)
  const avg = online.length
    ? Math.round(online.reduce((sum, i) => sum + (i.probe?.latencyMs ?? 0), 0) / online.length)
    : undefined
  const sorted = [...list].sort((a, b) => {
    const ao = a.probe?.online ? 0 : a.probe ? 2 : 1
    const bo = b.probe?.online ? 0 : b.probe ? 2 : 1
    if (ao !== bo) return ao - bo
    return (a.probe?.latencyMs ?? 99999) - (b.probe?.latencyMs ?? 99999)
  })
  return { total: list.length, online: online.length, offline: offline.length, avg, items: sorted }
})

function latencyClass(probe?: ProbeResult) {
  if (!probe) return 'pending'
  if (!probe.online) return 'offline'
  const ms = probe.latencyMs ?? 0
  if (ms < 50) return 'fast'
  if (ms < 150) return 'medium'
  return 'slow'
}

const maxDaily = computed(() => Math.max(1, ...props.stats.daily.map((d) => d.count)))

watch(
  [() => props.active, () => props.hosts.length],
  ([visible, count], [, oldCount]) => {
    if (visible && count > 0) void probeAll(count !== oldCount)
  },
  { immediate: true },
)
onMounted(() => {
  if (props.active && props.hosts.length) void probeAll(false)
})
</script>
<template>
  <div class="desk">
    <div class="content">
      <section class="banner">
        <Horizon />
        <div class="hero-layout">
          <div class="quick">
            <div class="hero-head row">
              <h1 class="hero-title">快速连接控制台</h1>
              <span class="hero-badge">原生 SSH · SFTP · 实时监控</span>
            </div>
            <form class="quick-form row" @submit.prevent="go()">
              <Terminal class="form-icon" />
              <input
                v-model.trim="text"
                @input="error = ''"
                @keydown="onSearchKeydown"
                spellcheck="false"
                aria-label="SSH 连接地址"
                placeholder="搜索已有主机 / IP / 备注，或直接输入 user@host:port"
                maxlength="430"
              />
              <button
                v-if="text"
                type="button"
                class="icon"
                title="清空"
                @click="text = ''; closeQuickAdd()"
              >
                <X />
              </button>
              <button type="button" class="icon" title="高级配置连接" @click="go(true)">
                <SlidersHorizontal />
              </button>
              <button class="primary">连接<ArrowRight /></button>
            </form>

            <!-- Smart match dropdown for existing saved hosts -->
            <div v-if="text && !showQuickAdd" class="match-panel">
              <template v-if="matchedHosts.length">
                <div class="match-header between">
                  <span>找到 {{ matchedHosts.length }} 台匹配主机（回车一键直连）</span>
                  <button type="button" class="match-add-link" @click="openQuickAdd()">
                    <Plus :size="13" />不是目标？快速新增
                  </button>
                </div>
                <button
                  v-for="(h, idx) in matchedHosts"
                  :key="key(h)"
                  type="button"
                  class="match-item"
                  :class="{ active: idx === selectedIndex }"
                  @mouseenter="selectedIndex = idx"
                  @click="emit('connect', h); text = ''"
                >
                  <i class="net-dot" :class="latencyClass(probes[key(h)])" />
                  <span class="match-name clip">{{ label(h) }}</span>
                  <code class="clip">{{ endpoint(h) }}</code>
                  <span v-if="h.group" class="tag">{{ h.group }}</span>
                  <span v-if="vaulted(h)" class="tag vault"><ShieldCheck :size="11" />免密</span>
                  <span v-if="probes[key(h)]?.online" class="ms-tag" :class="latencyClass(probes[key(h)])">
                    {{ probes[key(h)].latencyMs }} ms
                  </span>
                  <span class="go-label">一键连接 →</span>
                </button>
              </template>
              <div v-else class="match-empty between">
                <span>已有主机中未找到「{{ text }}」</span>
                <button type="button" class="quick-new-btn" @click="openQuickAdd()">
                  <Plus :size="14" />快速新增并测试连接
                </button>
              </div>
            </div>

            <!-- Inline quick-add + test connection panel -->
            <div v-if="showQuickAdd" class="quick-add" @input="invalidateQuickTest">
              <div class="between quick-add-head">
                <strong>快速新增 SSH 连接</strong>
                <button type="button" class="icon" title="收起" :disabled="quickBusy" @click="closeQuickAdd"><X :size="15" /></button>
              </div>
              <div class="qa-grid">
                <label>
                  <span>主机地址 / IP</span>
                  <input :disabled="quickBusy" v-model.trim="quickDraft.host" placeholder="例如 192.168.1.10" spellcheck="false" />
                </label>
                <label>
                  <span>端口</span>
                  <input :disabled="quickBusy" v-model.number="quickDraft.port" type="number" min="1" max="65535" />
                </label>
                <label>
                  <span>用户名</span>
                  <input :disabled="quickBusy" v-model.trim="quickDraft.user" placeholder="root" spellcheck="false" />
                </label>
                <label>
                  <span>连接名称（可选）</span>
                  <input :disabled="quickBusy" v-model.trim="quickDraft.name" placeholder="默认显示地址" maxlength="64" />
                </label>
              </div>
              <div class="qa-pass-row row">
                <div class="qa-pass-wrap row fill">
                  <input
                    ref="quickPassInput" :disabled="quickBusy"
                    :type="showQuickPass ? 'text' : 'password'"
                    autocomplete="current-password"
                    placeholder="输入登录密码（留空则仅测端口或连接时询问）"
                  />
                  <button
                    type="button"
                    class="icon"
                    :aria-pressed="showQuickPass"
                    title="显示或隐藏密码"
                    @click="showQuickPass = !showQuickPass"
                  >
                    <EyeOff v-if="showQuickPass" :size="15" /><Eye v-else :size="15" />
                  </button>
                </div>
                <label class="check qa-remember">
                  <input type="checkbox" :disabled="quickBusy" v-model="quickRemember" />记住密码
                </label>
              </div>
              <div
                v-if="quickTestResult"
                class="qa-test-msg row"
                :class="quickTestResult.ok ? 'ok' : 'fail'"
                role="status"
              >
                <CheckCircle2 v-if="quickTestResult.ok" :size="15" /><XCircle v-else :size="15" />
                <span>{{ quickTestResult.message }}</span>
              </div>
              <div class="qa-actions row">
                <button
                  type="button"
                  class="qa-btn-ghost"
                  :disabled="quickTesting || quickBusy || !quickDraft.host"
                  @click="testQuickAdd"
                >
                  <Loader2 v-if="quickTesting" :size="14" class="spin" /><PlugZap v-else :size="14" />
                  {{ quickTesting ? '测试中…' : '测试连接' }}
                </button>
                <div class="fill" />
                <button
                  type="button"
                  class="qa-btn-ghost"
                  :disabled="quickBusy || quickTesting || !quickDraft.host || !quickDraft.user"
                  @click="submitQuickAdd(false)"
                >
                  仅保存
                </button>
                <button
                  type="button"
                  class="primary"
                  :disabled="quickBusy || quickTesting || !quickDraft.host || !quickDraft.user"
                  @click="submitQuickAdd(true)"
                >
                  保存并连接<ArrowRight :size="14" />
                </button>
              </div>
            </div>

            <p v-if="error" class="invalid" role="alert">{{ error }}</p>
            <div v-else-if="!text && !showQuickAdd" class="hero-foot">
              <div v-if="scenes?.length" class="quick-chips row" aria-label="快捷直达主机与场景">
                  <span class="chips-label">场景恢复</span>
                  <button
                    v-for="s in scenes.slice(0, 3)"
                    :key="s.id"
                    type="button"
                    class="host-chip scene-chip"
                    :title="`一键恢复场景「${s.name}」(${s.hostKeys.length} 台主机)`"
                    @click="emit('restoreScene', s)"
                  >
                    <Layers :size="11" class="chip-scene" />
                    <span class="clip">{{ s.name }}</span>
                  </button>
              </div>
              <p v-else class="hero-hint">
                输入主机名、IP 或备注进行搜索，也可以直接粘贴 SSH 命令
              </p>
            </div>
          </div>

          <!-- Right telemetry status summary card -->
          <div class="hero-pulse" aria-label="实时运行状态">
            <div class="pulse-head between">
              <span class="row"><i class="pulse-dot" :class="{ live: activeSessions > 0 || networkSummary.online > 0 }" />工作区状态</span>
              <small>{{ probing ? '测速中' : '就绪' }}</small>
            </div>
            <div class="pulse-grid">
              <div class="pulse-stat">
                <strong>{{ networkSummary.online }}<small>/{{ networkSummary.total }}</small></strong>
                <span>在线主机</span>
              </div>
              <div class="pulse-stat">
                <strong>{{ networkSummary.avg != null ? networkSummary.avg : '—' }}<small v-if="networkSummary.avg != null">ms</small></strong>
                <span>平均延迟</span>
              </div>
              <div class="pulse-stat">
                <strong>{{ activeSessions }}</strong>
                <span>活跃会话</span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <section v-if="sessions.length || quickAccessHosts.length" class="panel-card">
        <div class="heading">
          <h2 class="row"><SquareTerminal :size="16" />继续工作</h2>
          <button class="more" @click="emit('choose', 'scenes')"><Layers :size="14" />工作场景<ChevronRight :size="14" /></button>
        </div>
        <div class="resume-grid">
          <button v-for="t in sessions" :key="t.slot" class="op-card session-card"
            :title="['切回会话', endpoint(t), t.cwd].filter(Boolean).join(' · ')" @click="emit('activate', t.slot)">
            <SquareTerminal :size="18" />
            <span class="launch-meta">
              <strong class="launch-name">{{ label(t) }}</strong>
              <small class="launch-sub">{{ t.cwd || endpoint(t) }}</small>
            </span>
            <small :class="{ connected: t.state === 'ready' }">{{ t.unread ? '新消息' : sessionState[t.state] }}</small>
          </button>
          <button v-for="{ host: h, kind } in quickAccessHosts" :key="key(h)" class="op-card session-card"
            :title="'连接 ' + endpoint(h)" @click="emit('connect', h)">
            <Star v-if="kind === 'fav'" class="chip-star" :size="17" /><Clock v-else :size="17" />
            <span class="launch-meta">
              <strong class="launch-name">{{ label(h) }}</strong>
              <small class="launch-sub">{{ endpoint(h) }}</small>
            </span>
            <small>{{ kind === 'fav' ? '收藏' : '最近' }}</small>
          </button>
        </div>
      </section>

      <!-- Network Latency & Connection History Analytics -->
      <div class="analytics-grid">
        <section class="panel-card">
          <div class="heading">
            <h2 class="row"><Activity :size="16" />服务器网络情况</h2>
            <div class="row net-badges">
              <span v-if="networkSummary.total" class="pill online">在线 {{ networkSummary.online }}</span>
              <span v-if="networkSummary.offline" class="pill offline">离线 {{ networkSummary.offline }}</span>
              <span v-if="networkSummary.avg != null" class="pill avg">均值 {{ networkSummary.avg }} ms</span>
              <button
                type="button"
                class="more"
                :disabled="probing || !hosts.length"
                title="重新检测所有服务器 TCP 延迟"
                @click="probeAll(true)"
              >
                <RefreshCw :size="13" :class="{ spin: probing }" />{{ probing ? '测速中…' : '测速' }}
              </button>
            </div>
          </div>
          <div v-if="networkSummary.items.length" class="list net-list" :class="{ 'card-fill': !transferHistory.length }">
            <button
              v-for="{ host: h, probe } in networkSummary.items"
              :key="key(h)"
              class="item net-item"
              :title="`${endpoint(h)}${h.note ? ' · ' + h.note : ''}`"
              @click="emit('connect', h)"
            >
              <i class="net-dot" :class="latencyClass(probe)" />
              <i
                v-if="hostColor(h)"
                class="host-color-bar"
                :style="{ background: hostColor(h) }"
                :title="hostColorLabel(h)"
              />
              <span class="clip net-name">{{ label(h) }}</span>
              <code class="clip net-addr">{{ endpoint(h) }}</code>
              <span class="latency-pill" :class="latencyClass(probe)">
                <template v-if="!probe">待检测</template>
                <template v-else-if="probe.online">
                  <Wifi :size="11" />{{ probe.latencyMs }} ms
                </template>
                <template v-else>
                  <WifiOff :size="11" />{{ probe.error || '离线' }}
                </template>
              </span>
            </button>
          </div>
          <div v-else class="list empty-card" :class="{ 'card-fill': !transferHistory.length }">
            <Server :size="22" />
            <span>保存主机后，可在这里查看在线状态和网络延迟</span>
            <div class="row">
              <button type="button" class="secondary" @click="openQuickAdd()"><Plus :size="14" />快速新增服务器</button>
              <button class="more" @click="emit('choose', 'transfer')">导入已有连接<ChevronRight :size="14" /></button>
            </div>
          </div>
          <template v-if="transferHistory.length">
            <div class="heading" style="margin-top: 10px"><h2 class="row"><ArrowUpDown :size="16" />最近传输</h2></div>
            <div class="list recent-files">
              <div v-for="r in transferHistory.slice(0, 5)" :key="r.id" class="item"
                :title="[r.hostKey, r.remotePath, r.name, r.error].filter(Boolean).join(' · ')">
                <small>{{ r.direction === 'upload' ? '↑ 上传' : '↓ 下载' }}</small>
                <strong class="clip">{{ r.name }}</strong>
                <span class="clip">{{ r.hostKey }}</span>
                <small>{{ formatShortTimestamp(r.finishedAt) }}</small>
                <small :class="r.status">{{ transferState[r.status] }}</small>
              </div>
            </div>
          </template>
        </section>

        <section class="panel-card">
          <div class="heading">
            <h2 class="row"><BarChart3 :size="16" />历史连接统计</h2>
            <small class="muted">近 7 天共 {{ stats.weekTotal }} 次</small>
          </div>
          <div class="list stats-card card-fill">
            <div class="kpi-row">
              <div class="kpi">
                <strong>{{ stats.total }}</strong>
                <small>累计连接</small>
              </div>
              <div class="kpi">
                <strong>{{ stats.today }}</strong>
                <small>今日连接</small>
              </div>
              <div class="kpi">
                <strong>{{ hosts.length }}</strong>
                <small>已存主机</small>
              </div>
              <div class="kpi">
                <strong>{{ activeSessions }}</strong>
                <small>当前会话</small>
              </div>
            </div>
            <div class="bars" aria-label="最近 7 天连接趋势">
              <div v-for="day in stats.daily" :key="day.date" class="bar-col" :title="`${day.date}：${day.count} 次`">
                <span class="bar-num">{{ day.count || '' }}</span>
                <div class="bar-track">
                  <div
                    class="bar-fill"
                    :style="{ height: day.count ? Math.max(14, Math.round((day.count / maxDaily) * 100)) + '%' : '4px' }"
                    :class="{ zero: !day.count }"
                  />
                </div>
                <small>{{ day.label }}</small>
              </div>
            </div>
            <div v-if="stats.topHosts.length" class="top-hosts">
              <div class="top-title">常用连接</div>
              <button
                v-for="item in stats.topHosts.slice(0, 3)"
                :key="item.key"
                type="button"
                class="top-row"
                :disabled="!item.host"
                @click="item.host && emit('connect', item.host)"
              >
                <span class="clip">{{ item.label }}</span>
                <code class="clip">{{ item.endpoint }}</code>
                <span class="count-pill">{{ item.count }} 次</span>
              </button>
            </div>
            <div v-else class="stats-empty-note">连接任意主机后自动记录 7 天趋势与高频服务器</div>
          </div>
        </section>
      </div>

      <!-- Linux quick ops + Quick commands -->
      <div class="bottom-grid">
        <section class="panel-card">
          <div class="heading"><h2>Linux 运维快捷入口</h2></div>
          <div class="ops-grid card-fill">
            <button type="button" class="op-card" @click="emit('configure')">
              <span class="app-icon op-blue"><Plus :size="18" /></span>
              <span class="launch-meta">
                <strong class="launch-name">新建 Linux 主机</strong>
                <small class="launch-sub">原生 SSH · SFTP · 监控</small>
              </span>
            </button>
            <button type="button" class="op-card" @click="emit('choose', 'transfer')">
              <span class="app-icon op-teal"><ArrowUpDown :size="17" /></span>
              <span class="launch-meta">
                <strong class="launch-name">导入与导出</strong>
                <small class="launch-sub">HexHub · FinalShell · JSON</small>
              </span>
            </button>
            <button type="button" class="op-card" @click="emit('choose', 'batch')">
              <span class="app-icon op-indigo"><SquareTerminal :size="17" /></span>
              <span class="launch-meta">
                <strong class="launch-name">多机批量巡检</strong>
                <small class="launch-sub">并发执行 · 差异对比</small>
              </span>
            </button>
            <button type="button" class="op-card" @click="emit('choose', 'keys')">
              <span class="app-icon op-amber"><KeyRound :size="17" /></span>
              <span class="launch-meta">
                <strong class="launch-name">SSH 密钥中心</strong>
                <small class="launch-sub">生成密钥 · 一键部署公钥</small>
              </span>
            </button>
          </div>
        </section>

        <section class="panel-card">
          <div class="heading">
            <h2 class="row"><CodeXml :size="16" />快捷命令</h2>
            <button class="more" @click="emit('commands')">管理<ChevronRight :size="14" /></button>
          </div>
          <div class="list">
            <button
              class="item"
              v-for="s in snippets.slice(0, 4)"
              :key="s.command"
              :title="'复制 ' + s.command"
              @click="emit('copy', s.command)"
            >
              <span class="clip">{{ s.name }}</span><code class="clip">{{ s.command }}</code
              ><Copy :size="14" />
            </button>
            <button v-if="!snippets.length" class="item" @click="emit('commands')">添加第一条命令</button>
          </div>
        </section>
      </div>

      <!-- Dismissible productivity tips bar -->
      <section v-if="!tipsDismissed" class="tips-bar" aria-label="效率小贴士">
        <div class="tips-head row">
          <Sparkles :size="14" />
          <strong>效率小贴士</strong>
        </div>
        <div class="tips-items">
          <span v-for="t in tips" :key="t.key" class="tip-chip">
            <kbd>{{ t.key }}</kbd>{{ t.text }}
          </span>
        </div>
        <button
          type="button"
          class="icon tips-close"
          title="不再显示效率小贴士"
          aria-label="关闭效率小贴士"
          @click="dismissTips"
        >
          <X :size="14" />
        </button>
      </section>
    </div>
  </div>
</template>
<style scoped>
.desk {
  overflow: auto;
  min-height: 0;
  flex: 1;
  container-type: inline-size;
}
.content {
  padding: clamp(10px, 1.6cqw, 18px) clamp(14px, 2.2cqw, 24px);
  max-width: 1640px;
  margin: auto;
  display: grid;
  gap: clamp(10px, 1.3cqw, 14px);
  grid-template-columns: minmax(0, 1fr);
}
/* Theme-adaptive Hero Banner */
.banner {
  isolation: isolate;
  position: relative;
  border-radius: 16px;
  overflow: hidden;
  color: var(--ink);
  background: var(--hero-bg);
  border: 1px solid var(--hero-border);
  box-shadow: var(--hero-shadow);
  transition: background 0.25s, border-color 0.25s, box-shadow 0.25s;
}
.hero-layout {
  position: relative;
  z-index: 1;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 238px;
  gap: 18px;
  align-items: center;
  padding: clamp(14px, 1.8cqw, 20px) clamp(16px, 2.2cqw, 24px);
}
.quick {
  min-width: 0;
}
.hero-head {
  gap: 10px;
  margin-bottom: 10px;
  flex-wrap: wrap;
}
.hero-title {
  font-size: clamp(17px, 2cqw, 20px);
  font-weight: 700;
  letter-spacing: 0.2px;
  margin: 0;
  color: var(--ink);
}
.hero-badge {
  font-size: 11px;
  font-weight: 500;
  padding: 2px 9px;
  border-radius: 99px;
  background: color-mix(in srgb, var(--accent) 11%, var(--card));
  border: 1px solid color-mix(in srgb, var(--accent) 22%, transparent);
  color: var(--blue);
}
.quick-form {
  background: var(--hero-input-bg);
  border: 1px solid color-mix(in srgb, var(--accent) 28%, var(--line));
  border-radius: 10px;
  padding: 4px;
  box-shadow: 0 4px 16px #162b5a12;
  gap: 4px;
  transition: border-color 0.2s, box-shadow 0.2s;
}
.quick-form:focus-within {
  border-color: var(--accent);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent);
}
.form-icon {
  margin-left: 8px;
  color: var(--blue);
  width: 17px;
  height: 17px;
  flex: none;
}
.quick-form input:not([type]) {
  border: 0;
  background: none;
  color: var(--ink);
  font: 13.5px var(--mono);
  outline: none;
  padding: 6px 6px;
  flex: 1;
  min-width: 0;
}
.quick-form input::placeholder {
  color: var(--muted);
  font: 13px 'Segoe UI Variable Text', 'Segoe UI', 'Microsoft YaHei', sans-serif;
}
.quick-form button.icon {
  color: var(--muted);
  width: 30px;
  height: 30px;
}
.quick-form button.icon:hover {
  background: var(--hover);
  color: var(--ink);
}
.quick-form button.primary {
  padding: 7px 15px;
  background: linear-gradient(135deg, #3565e8, #4f46e5);
}
.quick-form button.primary:hover {
  filter: brightness(1.07);
}
/* Hero right telemetry card */
.hero-pulse {
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--hero-pulse-bg);
  border: 1px solid var(--hero-border);
  display: grid;
  gap: 10px;
}
.pulse-head {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--sub);
}
.pulse-head small {
  font-weight: 400;
  color: var(--muted);
}
.pulse-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--muted);
}
.pulse-dot.live {
  background: var(--green);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--green) 22%, transparent);
}
.pulse-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 6px;
}
.pulse-stat {
  display: grid;
  gap: 2px;
}
.pulse-stat strong {
  font: 700 16px/1.15 var(--mono);
  color: var(--ink);
}
.pulse-stat strong small {
  font-size: 11px;
  font-weight: 500;
  color: var(--muted);
  margin-left: 1px;
}
.pulse-stat span {
  font-size: 10.5px;
  color: var(--muted);
}
/* Match dropdown & Quick Add (theme-adaptive) */
.match-panel,
.quick-add {
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--card);
  border: 1px solid color-mix(in srgb, var(--accent) 26%, var(--line));
  box-shadow: var(--shadow);
  display: grid;
  gap: 6px;
}
.match-header {
  font-size: 11.5px;
  color: var(--muted);
  padding: 0 4px 5px;
  border-bottom: 1px solid var(--line);
}
.match-add-link {
  color: var(--blue);
  font-size: 11.5px;
  padding: 2px 6px;
  gap: 3px;
}
.match-add-link:hover {
  background: var(--soft);
}
.match-item {
  width: 100%;
  justify-content: flex-start;
  padding: 7px 8px;
  border-radius: 7px;
  color: var(--ink);
  gap: 8px;
  font-size: 12.5px;
}
.match-item:hover,
.match-item.active {
  background: var(--soft);
  color: var(--ink);
}
.match-name {
  font-weight: 600;
  max-width: 150px;
}
.match-item code {
  color: var(--blue);
  font-size: 12px;
}
.tag {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--hover);
  color: var(--sub);
}
.tag.vault {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
}
.ms-tag {
  font: 11px var(--mono);
  padding: 1px 6px;
  border-radius: 4px;
}
.go-label {
  margin-left: auto;
  font-size: 11.5px;
  color: var(--blue);
}
.match-empty {
  font-size: 12.5px;
  color: var(--sub);
  padding: 2px 4px;
}
.quick-new-btn {
  background: var(--soft);
  border: 1px solid color-mix(in srgb, var(--accent) 30%, transparent);
  color: var(--blue);
  padding: 5px 11px;
  font-size: 12px;
}
.quick-new-btn:hover {
  background: color-mix(in srgb, var(--accent) 18%, var(--soft));
}
.quick-add-head {
  font-size: 13px;
  color: var(--ink);
}
.quick-add-head .icon {
  color: var(--muted);
  width: 24px;
  height: 24px;
}
.qa-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.3fr) 74px minmax(0, 0.9fr) minmax(0, 1fr);
  gap: 8px;
}
.qa-grid label {
  display: grid;
  gap: 4px;
  font-size: 11px;
  color: var(--muted);
}
.quick-add input:not([type='checkbox']) {
  background: var(--field);
  border: 1px solid var(--line);
  color: var(--ink);
  padding: 6px 8px;
  font-size: 12.5px;
  border-radius: 7px;
}
.qa-pass-row {
  gap: 10px;
}
.qa-pass-wrap {
  gap: 4px;
}
.qa-pass-wrap .icon {
  color: var(--muted);
  width: 30px;
  height: 30px;
}
.qa-remember {
  font-size: 12px;
  color: var(--sub);
  white-space: nowrap;
}
.qa-test-msg {
  padding: 6px 10px;
  border-radius: 7px;
  font-size: 12px;
  gap: 6px;
}
.qa-test-msg.ok {
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
  border: 1px solid color-mix(in srgb, var(--green) 32%, transparent);
}
.qa-test-msg.fail {
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  color: var(--danger);
  border: 1px solid color-mix(in srgb, var(--danger) 32%, transparent);
}
.qa-actions {
  gap: 8px;
  margin-top: 2px;
}
.qa-btn-ghost {
  background: var(--hover);
  border: 1px solid var(--line);
  color: var(--ink);
  padding: 6px 12px;
  font-size: 12px;
}
.qa-btn-ghost:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--blue);
}
.hero-foot {
  margin-top: 9px;
}
.hero-hint {
  color: var(--muted);
  font-size: 12px;
  margin: 0;
}
.quick-chips {
  gap: 6px;
  flex-wrap: wrap;
}
.chips-label {
  font-size: 11.5px;
  color: var(--muted);
}
.host-chip {
  max-width: 170px;
  padding: 3px 9px;
  gap: 5px;
  border-radius: 99px;
  font-size: 11.5px;
  background: color-mix(in srgb, var(--card) 82%, transparent);
  border: 1px solid var(--line);
  color: var(--sub);
}
.host-chip:hover {
  border-color: var(--accent);
  color: var(--blue);
  background: var(--card);
}
.chip-star {
  color: #f59e0b;
  flex: none;
}
.chip-scene {
  color: var(--blue);
  flex: none;
}
.scene-chip {
  border-color: color-mix(in srgb, var(--accent) 34%, var(--line));
  background: color-mix(in srgb, var(--soft) 80%, var(--card));
}
.session-card:only-child .launch-meta {
  display: flex;
  gap: 14px;
  align-items: baseline;
}
.resume-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 250px), 1fr));
  gap: 10px;
  max-height: 154px;
  overflow: auto;
}
.session-card > small {
  margin-left: auto;
  flex: none;
  color: var(--muted);
}
.session-card > svg {
  flex: none;
  color: var(--blue);
}
.session-card > svg.chip-star { color: #e99a13; }
.session-card > small.connected { color: var(--green); }
.session-card:hover { background: var(--soft); }
.quick p.invalid {
  color: var(--danger);
  font-size: 12px;
  margin: 8px 0 0;
}
/* Dashboard cards & symmetry */
.analytics-grid,
.bottom-grid {
  display: grid;
  grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
  gap: 14px;
  align-items: stretch;
}
.panel-card {
  min-width: 0;
  display: flex;
  flex-direction: column;
}
.card-fill {
  flex: 1;
}
.ops-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}
.op-card,
.list {
  background: var(--card);
  border: 1px solid var(--line);
  border-radius: 12px;
  box-shadow: var(--shadow);
}
.op-card {
  gap: 10px;
  text-align: left;
  justify-content: flex-start;
  padding: 12px 12px;
  min-width: 0;
}
.op-card:hover {
  border-color: var(--blue);
}
.launch-meta {
  display: grid;
  gap: 2px;
  min-width: 0;
}
.launch-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.launch-sub {
  font-size: 11px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.item > svg {
  color: var(--muted);
  width: 15px;
  height: 15px;
  flex: none;
}
.app-icon {
  display: grid;
  place-items: center;
  flex: none;
  border-radius: 8px;
  width: 32px;
  height: 32px;
  color: white;
  box-shadow: inset 0 0 0 1px #ffffff20;
}
.op-blue {
  background: linear-gradient(135deg, #3b82f6, #2563eb);
}
.op-teal {
  background: linear-gradient(135deg, #14b8a6, #0d9488);
}
.op-indigo {
  background: linear-gradient(135deg, #6366f1, #4f46e5);
}
.op-amber {
  background: linear-gradient(135deg, #f59e0b, #d97706);
}
h2 svg,
.more {
  color: var(--blue);
}
.more {
  padding: 4px 6px;
  gap: 4px;
  font-size: 12px;
}
.list {
  padding: 4px 13px;
}
.net-badges {
  gap: 6px;
}
.pill {
  font: 11px var(--mono);
  padding: 2px 7px;
  border-radius: 99px;
}
.pill.online {
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
}
.pill.offline {
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  color: var(--danger);
}
.pill.avg {
  background: var(--soft);
  color: var(--blue);
}
.net-list {
  max-height: 260px;
  overflow: auto;
}
.net-dot {
  display: inline-block;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex: none;
  background: var(--muted);
}
.net-dot.fast {
  background: var(--green);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--green) 18%, transparent);
}
.net-dot.medium {
  background: #f59e0b;
}
.net-dot.slow {
  background: #f97316;
}
.net-dot.offline {
  background: var(--danger);
}
.net-name {
  font-weight: 500;
  color: var(--ink);
  max-width: 140px;
}
.host-color-bar {
  display: inline-block;
  width: 3px;
  height: 14px;
  border-radius: 99px;
  flex: none;
}
.net-addr {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}
.latency-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font: 11.5px var(--mono);
  padding: 2px 8px;
  border-radius: 6px;
  flex: none;
}
.latency-pill.fast,
.ms-tag.fast {
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
}
.latency-pill.medium,
.ms-tag.medium {
  background: #f59e0b22;
  color: #f59e0b;
}
.latency-pill.slow,
.ms-tag.slow {
  background: #f9731622;
  color: #f97316;
}
.latency-pill.offline {
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  color: var(--danger);
}
.latency-pill.pending {
  background: var(--hover);
  color: var(--muted);
}
.recent-files {
  max-height: 154px;
  overflow: auto;
}
.recent-files .item {
  display: grid;
  grid-template-columns: auto minmax(0, 1.2fr) minmax(0, 1fr) auto auto;
  font-size: 12px;
}
.recent-files strong { font-weight: 500; color: var(--ink); }
.recent-files small { font-size: 11px; white-space: nowrap; }
.recent-files .done { color: var(--green); }
.recent-files .failed { color: var(--danger); }
.empty-card {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 9px;
  padding: 22px 14px;
  color: var(--muted);
  font-size: 12.5px;
  text-align: center;
}
.stats-card {
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.kpi-row {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}
.kpi {
  padding: 7px 9px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
  display: grid;
  gap: 2px;
}
.kpi strong {
  font: 700 17px/1.2 var(--mono);
  color: var(--blue);
}
.kpi small {
  font-size: 11px;
  color: var(--muted);
}
.bars {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 6px;
  align-items: end;
  height: 70px;
  padding-top: 4px;
}
.bar-col {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  height: 100%;
}
.bar-num {
  font: 10.5px var(--mono);
  color: var(--muted);
  min-height: 13px;
}
.bar-track {
  flex: 1;
  width: 100%;
  max-width: 24px;
  display: flex;
  align-items: flex-end;
  justify-content: center;
}
.bar-fill {
  width: 100%;
  border-radius: 5px 5px 2px 2px;
  background: linear-gradient(180deg, #38bdf8, var(--accent));
  transition: height 0.2s;
}
.bar-fill.zero {
  background: var(--line);
}
.bar-col small {
  font: 10.5px var(--mono);
  color: var(--muted);
}
.stats-empty-note {
  margin-top: auto;
  padding-top: 6px;
  border-top: 1px dashed var(--line);
  font-size: 11.5px;
  color: var(--muted);
  text-align: center;
}
.top-hosts {
  border-top: 1px solid var(--line);
  padding-top: 8px;
  display: grid;
  gap: 4px;
}
.top-title {
  font-size: 11.5px;
  color: var(--muted);
  margin-bottom: 2px;
}
.top-row {
  width: 100%;
  justify-content: flex-start;
  padding: 5px 6px;
  gap: 8px;
  font-size: 12px;
  color: var(--sub);
}
.top-row code {
  margin-left: auto;
  color: var(--muted);
  font-size: 11.5px;
}
.count-pill {
  font: 11px var(--mono);
  padding: 1px 7px;
  border-radius: 99px;
  background: var(--soft);
  color: var(--blue);
  flex: none;
}
.item {
  display: flex;
  width: 100%;
  gap: 9px;
  align-items: center;
  justify-content: space-between;
  height: 36px;
  padding: 0 3px;
  border-radius: 0;
  color: var(--sub);
}
.item + .item {
  border-top: 1px solid var(--line);
}
.item code {
  margin-left: auto;
  max-width: 52%;
  font-size: 12px;
  color: var(--blue);
}
.tips-bar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 13px;
  border-radius: 12px;
  background: color-mix(in srgb, var(--blue) 6%, var(--card));
  border: 1px solid color-mix(in srgb, var(--blue) 22%, var(--line));
}
.tips-head {
  gap: 6px;
  flex: none;
  font-size: 12px;
  color: var(--blue);
}
.tips-items {
  display: flex;
  flex-wrap: wrap;
  gap: 5px 12px;
  flex: 1;
  min-width: 0;
}
.tip-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11.5px;
  color: var(--sub);
}
.tip-chip kbd {
  font: 600 10.5px var(--mono);
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--card);
  border: 1px solid var(--line);
  color: var(--ink);
}
.tips-close {
  flex: none;
  width: 24px;
  height: 24px;
  color: var(--muted);
}
.tips-close:hover {
  color: var(--ink);
}
.spin {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
@container (max-width: 820px) {
  .hero-layout {
    grid-template-columns: 1fr;
  }
  .analytics-grid,
  .bottom-grid {
    grid-template-columns: 1fr;
  }
  .qa-grid {
    grid-template-columns: 1fr 80px;
  }
}
@container (max-width: 560px) {
  .recent-files .item {
    grid-template-columns: auto minmax(0, 1fr) auto auto;
  }
  .recent-files span { display: none; }
  .ops-grid {
    grid-template-columns: 1fr;
  }
  .kpi-row {
    grid-template-columns: repeat(2, 1fr);
  }
}
</style>
