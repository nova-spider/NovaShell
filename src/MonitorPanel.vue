<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef, useTemplateRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  Activity,
  ArrowDownUp,
  Box,
  ChevronRight,
  Clock3,
  Cpu,
  HardDrive,
  Network,
  Pause,
  Play,
  RefreshCw,
  RotateCw,
  ScrollText,
  Server,
  Settings2,
  Skull,
  Square,
  Terminal,
  XCircle,
} from 'lucide-vue-next'
import { askConfirm } from './useConfirm'
import { shellQuote } from './safety'
import { evaluateHostMetrics } from './useAlerts'

interface DiskUsage {
  mount: string
  fsType: string
  sizeKb: number
  usedKb: number
  usedPct: number
}
interface ProcessInfo {
  pid: number
  user: string
  cpu: number
  mem: number
  command: string
}
interface PortInfo {
  proto: string
  address: string
  process: string
}
interface ServiceInfo {
  unit: string
  load: string
  active: string
  sub: string
  description: string
}
interface DockerContainer {
  id: string
  shortId: string
  name: string
  image: string
  state: string
  status: string
  ports: string
}
interface SystemInfo {
  hostname: string
  os: string
  kernel: string
  arch: string
  cpuModel: string
  cpuCores: number
  ips: string[]
}
interface Metrics {
  cpu: number
  memory: number
  memUsedKb?: number
  memTotalKb?: number
  swapUsedKb?: number
  swapTotalKb?: number
  disk: number
  load: number
  load5?: number
  load15?: number
  uptime: number
  rxBytesPerSec?: number
  txBytesPerSec?: number
  disks?: DiskUsage[]
  processes?: ProcessInfo[]
  memProcesses?: ProcessInfo[]
  ports?: PortInfo[]
}
type Sample = Metrics & { time: number }
const props = defineProps<{ id: string; hostLabel?: string; active: boolean; compact?: boolean }>()
const emit = defineEmits<{ expand: []; notify: [text: string]; runCommand: [command: string] }>()
const diagTab = shallowRef<'cpu' | 'mem' | 'ports' | 'services' | 'docker'>('cpu')
const procQuery = shallowRef('')
const killingPid = shallowRef(0)
const services = shallowRef<ServiceInfo[]>([])
const servicesLoading = shallowRef(false)
const servicesError = shallowRef('')
const serviceFilter = shallowRef<'all' | 'active' | 'failed'>('all')
const serviceBusyUnit = shallowRef('')
const containers = shallowRef<DockerContainer[]>([])
const dockerLoading = shallowRef(false)
const dockerError = shallowRef('')
const dockerFilter = shallowRef<'all' | 'running' | 'stopped'>('all')
const dockerBusyId = shallowRef('')
const servicePanel = useTemplateRef<HTMLElement>('servicePanel')
watch([serviceFilter, procQuery], () => {
  if (diagTab.value === 'services') servicePanel.value?.scrollIntoView({block:'start'})
}, {flush:'post'})
let servicesGen = 0
let dockerGen = 0
const interval = 4500
const ranges = [1, 5]

function useSampler() {
  const samples = shallowRef<Sample[]>([])
  const info = shallowRef<SystemInfo>()
  const visible = shallowRef(false)
  const paused = shallowRef(false)
  const busy = shallowRef(false)
  const error = shallowRef('')
  const enabled = computed(() => !!props.id && props.active && visible.value && !paused.value)
  let timer: number | undefined
  let generation = 0
  let disposed = false
  let failures = 0

  async function loadInfo(sessionId: string, request: number) {
    try {
      const data = await invoke<SystemInfo>('system_info', { id: sessionId })
      if (!disposed && request === generation) info.value = data
    } catch {
      // System info is optional; metrics still run if uname/os-release fails.
    }
  }

  async function sample() {
    if (disposed || !enabled.value || busy.value) return
    const request = generation
    busy.value = true
    error.value = ''
    try {
      const metrics = await invoke<Metrics>('metrics', { id: props.id })
      if (request !== generation) return
      failures = 0
      const time = Date.now()
      const recent = samples.value.filter((s) => s.time > time - 300_000 && s.time < time)
      samples.value = [...recent.slice(-70), { ...metrics, time }]
      evaluateHostMetrics(props.id, props.hostLabel || info.value?.hostname || '远端主机', {
        cpu: metrics.cpu,
        memory: metrics.memory,
        disk: metrics.disk,
        load: metrics.load,
      })
    } catch (cause) {
      if (request === generation) error.value = String(cause) || '当前无法采集系统指标'
    } finally {
      busy.value = false
      // An in-flight invoke cannot be cancelled. Resume only the current session.
      if (!disposed && enabled.value) {
        const delay = error.value ? Math.min(60000, interval * 2 ** ++failures) : interval
        timer = window.setTimeout(sample, request === generation ? delay : 0)
      }
    }
  }

  function updateVisibility() {
    visible.value = !document.hidden
  }
  watch([() => props.id, enabled], ([id, active], [oldId]) => {
    generation++
    window.clearTimeout(timer)
    if (id !== oldId) {
      samples.value = []
      info.value = undefined
      error.value = ''
      paused.value = false
    }
    if (active) {
      if (!info.value) void loadInfo(id, generation)
      void sample()
    }
  })
  onMounted(() => {
    document.addEventListener('visibilitychange', updateVisibility)
    updateVisibility()
  })
  onBeforeUnmount(() => {
    disposed = true
    generation++
    window.clearTimeout(timer)
    document.removeEventListener('visibilitychange', updateVisibility)
  })
  return { samples, info, error, busy, paused, enabled, retry: sample }
}

const { samples, info, error, busy, paused, enabled, retry } = useSampler()
const latest = computed(() => samples.value.at(-1))
const minutes = shallowRef(1)
function savedSection(key: string) {
  const open = shallowRef(true)
  try {
    open.value = localStorage.getItem(key) !== 'false'
  } catch {}
  watch(open, value => {
    try { localStorage.setItem(key, String(value)) } catch {}
  }, { flush: 'sync' })
  return open
}
const trendOpen = savedSection('monitorTrendOpen')
const hostOpen = savedSection('monitorHostOpen')
const diskOpen = savedSection('monitorDiskOpen')
const peakDisk = computed(() => {
  const data = latest.value
  if (!data) return
  return data.disks?.length ? Math.max(...data.disks.map(d => d.usedPct)) : data.disk
})
const history = computed(() => {
  const end = latest.value?.time ?? 0
  const start = end - minutes.value * 60_000
  return samples.value
    .filter((s) => s.time >= start)
    .map((s) => ({
      ...s,
      x: (260 * (s.time - start)) / (end - start),
    }))
})
const series = computed(() =>
  (['cpu', 'memory'] as const).map((key) => ({
    key,
    label: key === 'cpu' ? 'CPU' : '内存',
    value: latest.value?.[key].toFixed(1) ?? '—',
    // Leave a gap when the panel was hidden or a sample failed.
    path: history.value
      .map((s, i, all) => {
        const split = i === 0 || s.time - all[i - 1].time > 2 * interval
        return (split ? 'M' : 'L') + s.x.toFixed(2) + ' ' + (100 - s[key]).toFixed(2)
      })
      .join(' '),
  })),
)
const status = computed(() => {
  if (!enabled.value) return '已暂停'
  if (error.value) return '采样失败'
  return latest.value ? '实时采样' : '正在采样…'
})
const uptime = computed(() => {
  const seconds = latest.value?.uptime
  if (seconds == null) return '—'
  if (seconds < 60) return seconds + ' 秒'
  const days = Math.floor(seconds / 86400)
  const hours = Math.floor(seconds / 3600) % 24
  const mins = Math.floor(seconds / 60) % 60
  return [days && days + ' 天', hours && hours + ' 小时', mins && mins + ' 分'].filter(Boolean).join(' ')
})
const clock = (time: number) => new Date(time).toTimeString().slice(0, 8)
function formatKb(kb?: number) {
  if (kb == null || !Number.isFinite(kb)) return ''
  const units = ['KiB', 'MiB', 'GiB', 'TiB']
  let value = kb
  let i = 0
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024
    i++
  }
  return `${value.toFixed(i >= 2 ? 1 : 0)} ${units[i]}`
}
function formatRate(bytesPerSec?: number) {
  if (bytesPerSec == null || !Number.isFinite(bytesPerSec) || bytesPerSec < 0) return '—'
  const units = ['B/s', 'KiB/s', 'MiB/s', 'GiB/s']
  let value = bytesPerSec
  let i = 0
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024
    i++
  }
  return `${value.toFixed(i && value < 10 ? 1 : 0)} ${units[i]}`
}
const memDetail = computed(() => {
  const s = latest.value
  if (!s?.memTotalKb || s.memUsedKb == null) return ''
  const [used, unit] = formatKb(s.memUsedKb).split(' ')
  const [total, totalUnit] = formatKb(s.memTotalKb).split(' ')
  const usedLabel = unit === totalUnit ? used : used + ' ' + unit
  return usedLabel + ' / ' + total + ' ' + totalUnit
})
const swapDetail = computed(() => {
  const s = latest.value
  if (!s?.swapTotalKb || s.swapUsedKb == null) return ''
  const pct = (100 * s.swapUsedKb) / s.swapTotalKb
  return `${formatKb(s.swapUsedKb)} / ${formatKb(s.swapTotalKb)} (${pct.toFixed(0)}%)`
})
const loadsText = computed(() => {
  const s = latest.value
  if (!s) return '—'
  const parts = [s.load.toFixed(2)]
  if (s.load5 != null) parts.push(s.load5.toFixed(2))
  if (s.load15 != null) parts.push(s.load15.toFixed(2))
  return parts.join(' / ')
})
const network = computed(() => {
  const rx = latest.value?.rxBytesPerSec
  const tx = latest.value?.txBytesPerSec
  return rx != null && tx != null ? { rx: formatRate(rx), tx: formatRate(tx) } : undefined
})
const shownProcesses = computed(() => {
  const src =
    diagTab.value === 'mem' && latest.value?.memProcesses?.length
      ? latest.value.memProcesses
      : (latest.value?.processes ?? [])
  const q = procQuery.value.trim().toLowerCase()
  return q ? src.filter((p) => `${p.pid} ${p.user} ${p.command}`.toLowerCase().includes(q)) : src
})
const shownPorts = computed(() => {
  const src = latest.value?.ports ?? []
  const q = procQuery.value.trim().toLowerCase()
  return q ? src.filter((p) => `${p.proto} ${p.address} ${p.process}`.toLowerCase().includes(q)) : src
})
const shownServices = computed(() => {
  let src = services.value
  if (serviceFilter.value === 'active') src = src.filter((s) => s.active === 'active')
  else if (serviceFilter.value === 'failed') src = src.filter((s) => s.active === 'failed')
  const q = procQuery.value.trim().toLowerCase()
  return q ? src.filter((s) => `${s.unit} ${s.active} ${s.sub} ${s.description}`.toLowerCase().includes(q)) : src
})
const shownContainers = computed(() => {
  let src = containers.value
  if (dockerFilter.value === 'running') src = src.filter((c) => c.state === 'running')
  else if (dockerFilter.value === 'stopped') src = src.filter((c) => c.state !== 'running')
  const q = procQuery.value.trim().toLowerCase()
  return q ? src.filter((c) => `${c.name} ${c.image} ${c.shortId} ${c.ports}`.toLowerCase().includes(q)) : src
})
async function loadDocker() {
  const sessionId = props.id
  if (!sessionId) return
  const gen = ++dockerGen
  dockerLoading.value = true
  dockerError.value = ''
  try {
    const data = await invoke<DockerContainer[]>('docker_list', { id: sessionId })
    if (gen !== dockerGen || props.id !== sessionId) return
    containers.value = data
  } catch (e) {
    if (gen !== dockerGen || props.id !== sessionId) return
    dockerError.value = String(e)
  } finally {
    if (gen === dockerGen) dockerLoading.value = false
  }
}
async function controlContainer(c: DockerContainer, action: 'start' | 'stop' | 'restart') {
  if (dockerBusyId.value) return
  const sessionId = props.id
  const labels = { start: '启动', stop: '停止', restart: '重启' }
  const ok = await askConfirm({
    title: `${labels[action]} Docker 容器`,
    message: `确定对容器「${c.name}」(${c.shortId}) 执行 docker ${action}？`,
    confirmText: labels[action],
    danger: action === 'stop' || action === 'restart',
  })
  if (!ok || sessionId !== props.id || dockerBusyId.value) return
  dockerBusyId.value = c.id
  try {
    const msg = await invoke<string>('docker_action', { id: props.id, containerId: c.id, action })
    if (sessionId !== props.id) return
    emit('notify', msg)
    await loadDocker()
  } catch (e) {
    emit('notify', String(e))
  } finally {
    if (sessionId === props.id) dockerBusyId.value = ''
  }
}
function execContainerShell(c: DockerContainer) {
  emit('runCommand', `docker exec -it ${c.shortId} sh -c 'command -v bash >/dev/null && exec bash || exec sh'`)
}
function tailContainerLogs(c: DockerContainer) {
  emit('runCommand', `docker logs -f --tail 100 ${c.shortId}`)
}
async function loadServices() {
  const sessionId = props.id
  if (!sessionId) return
  const gen = ++servicesGen
  servicesLoading.value = true
  servicesError.value = ''
  try {
    const data = await invoke<ServiceInfo[]>('list_services', { id: sessionId })
    if (gen !== servicesGen || props.id !== sessionId) return
    services.value = data
  } catch (e) {
    if (gen !== servicesGen || props.id !== sessionId) return
    servicesError.value = String(e)
  } finally {
    if (gen === servicesGen) servicesLoading.value = false
  }
}
watch(
  () => props.id,
  () => {
    servicesGen++
    dockerGen++
    services.value = []
    servicesError.value = ''
    servicesLoading.value = false
    serviceBusyUnit.value = ''
    containers.value = []
    dockerError.value = ''
    dockerLoading.value = false
    dockerBusyId.value = ''
    killingPid.value = 0
    if (diagTab.value === 'services' && props.id) {
      void loadServices()
    } else if (diagTab.value === 'docker' && props.id) {
      void loadDocker()
    }
  },
)
watch(diagTab, (tab) => {
  if (tab === 'services' && props.id && !services.value.length && !servicesLoading.value) {
    void loadServices()
  } else if (tab === 'docker' && props.id && !containers.value.length && !dockerLoading.value) {
    void loadDocker()
  }
})
async function controlService(svc: ServiceInfo, action: 'start' | 'stop' | 'restart' | 'reload') {
  if (serviceBusyUnit.value) return
  const sessionId = props.id
  const labels = { start: '启动', stop: '停止', restart: '重启', reload: '重载配置' }
  const ok = await askConfirm({
    title: `${labels[action]}系统服务`,
    message: `确定对远端 systemd 服务「${svc.unit}」执行 systemctl ${action}？`,
    confirmText: labels[action],
    danger: action === 'stop' || action === 'restart',
  })
  if (!ok || sessionId !== props.id || serviceBusyUnit.value) return
  serviceBusyUnit.value = svc.unit
  try {
    const msg = await invoke<string>('service_action', { id: props.id, unit: svc.unit, action })
    if (sessionId !== props.id) return
    emit('notify', msg)
    await loadServices()
  } catch (e) {
    emit('notify', String(e))
  } finally {
    if (sessionId === props.id) serviceBusyUnit.value = ''
  }
}
function tailServiceLogs(unit: string) {
  emit('runCommand', `journalctl -xeu ${shellQuote(unit)} -n 80 -f`)
}
async function terminateProcess(p: ProcessInfo, force = false) {
  if (killingPid.value || p.pid < 2) return
  if (
    !(await askConfirm({
      title: force ? '强制结束远端进程 (SIGKILL)' : '终止远端进程 (SIGTERM)',
      message: `确定向进程「${p.command}」(PID ${p.pid} · 用户 ${p.user}) 发送 ${force ? 'SIGKILL (-9) 立即强制终止' : 'SIGTERM 优雅终止'}信号？`,
      confirmText: force ? '强制结束 (-9)' : '终止进程',
      danger: true,
    }))
  )
    return
  killingPid.value = p.pid
  try {
    await invoke('kill_process', { id: props.id, pid: p.pid, force })
    emit('notify', `已向 PID ${p.pid} (${p.command}) 发送 ${force ? 'SIGKILL' : 'SIGTERM'} 信号`)
    void retry()
  } catch (e) {
    emit('notify', String(e))
  } finally {
    killingPid.value = 0
  }
}
</script>

<template>
  <div v-if="compact" class="mini-monitor">
    <div class="mini-top">
      <span class="mini-stat cpu">
        <small>CPU</small><b>{{ latest ? latest.cpu.toFixed(1) + '%' : '—' }}</b>
      </span>
      <span class="mini-stat memory">
        <small>内存</small><b>{{ latest ? latest.memory.toFixed(1) + '%' : '—' }}</b>
      </span>
      <span class="mini-stat">
        <small>磁盘 /</small
        ><b :class="{ failed: latest && latest.disk >= 90 }">{{ latest ? latest.disk.toFixed(0) + '%' : '—' }}</b>
      </span>
      <button type="button" class="mini-more" title="展开完整系统信息监控" @click="emit('expand')">
        详情<ChevronRight :size="13" />
      </button>
    </div>
    <div class="mini-bottom">
      <span v-if="error" class="failed clip" :title="error">{{ error }}</span>
      <template v-else>
        <span v-if="network" class="net-rates">
          <span class="net-rx">↓ {{ network.rx }}</span>
          <span class="net-tx">↑ {{ network.tx }}</span>
        </span>
        <span v-else class="muted">网速 —</span>
        <span class="muted clip">负载 {{ latest?.load.toFixed(2) ?? '—' }}</span>
      </template>
      <button
        type="button"
        class="icon mini-btn"
        :title="paused ? '继续采样' : '暂停采样'"
        @click="paused = !paused"
      >
        <Play v-if="paused" :size="13" /><Pause v-else :size="13" />
      </button>
    </div>
  </div>
  <div v-else class="monitor">
    <div class="sampling">
      <span class="status" :class="{ live: enabled && latest && !error, failed: error }">{{ status }}</span>
      <span v-if="latest" class="timestamp">上次更新 {{ clock(latest.time) }}</span>
      <button
        type="button"
        class="icon"
        :title="paused ? '继续采样' : '暂停采样'"
        :aria-label="paused ? '继续采样' : '暂停采样'"
        @click="paused = !paused"
      >
        <Play v-if="paused" :size="15" /><Pause v-else :size="15" />
      </button>
    </div>
    <div v-if="error" class="failure" role="alert">
      <span>{{ error }}</span>
      <button type="button" :disabled="busy || !enabled" @click="retry"><RefreshCw :size="13" />重试</button>
    </div>

    <div v-if="info && (info.hostname || info.os)" class="sys-card">
      <button type="button" class="sys-head fold" :aria-expanded="hostOpen"
        :title="hostOpen ? '收起主机信息' : '展开主机信息'" @click="hostOpen = !hostOpen">
        <Server :size="15" />
        <strong class="clip">{{ info.hostname || 'Linux 主机' }}</strong>
        <span v-if="info.arch" class="badge">{{ info.arch }}</span>
        <ChevronRight class="caret" :size="15" />
      </button>
      <template v-if="hostOpen">
      <div v-if="info.os" class="sys-line">{{ info.os }}</div>
      <div v-if="info.kernel" class="sys-sub">{{ info.kernel }}</div>
      <div v-if="info.cpuModel || info.cpuCores" class="sys-sub">
        <Cpu :size="12" />{{ info.cpuModel || 'CPU' }}{{ info.cpuCores ? ` · ${info.cpuCores} 核` : '' }}
      </div>
      <div v-if="info.ips.length" class="sys-sub">IP: {{ info.ips.join(', ') }}</div>
      </template>
    </div>

    <section class="trend" aria-label="CPU 与内存趋势">
      <button class="values" type="button" :aria-expanded="trendOpen"
        :title="trendOpen ? '收起趋势图' : '展开趋势图'" @click="trendOpen = !trendOpen">
        <span v-for="line in series" :key="line.key" :class="['legend', line.key]">
          {{ line.label }}<strong>{{ line.value }}{{ latest ? '%' : '' }}</strong>
        </span>
        <ChevronRight :size="15" aria-hidden="true" />
      </button>
      <div class="trend-bar">
        <span class="sub-val" :title="memDetail">内存 {{ memDetail || '—' }}</span>
        <div v-if="trendOpen" class="period" role="group" aria-label="历史时长">
          <button v-for="range in ranges" :key="range" type="button"
            :aria-pressed="minutes === range" @click="minutes = range">{{ range }} 分钟</button>
        </div>
      </div>
      <template v-if="trendOpen">
        <div class="plot" :title="'最近 ' + minutes + ' 分钟，右侧为最新采样'">
          <div class="axis"><span>100%</span><span>50%</span><span>0%</span></div>
          <svg class="graph" viewBox="0 0 260 100" preserveAspectRatio="none" aria-hidden="true">
            <path class="grid" d="M0 0H260 M0 50H260 M0 100H260 M65 0V100 M130 0V100 M195 0V100" />
            <g v-for="line in series" :key="line.key" :class="line.key">
              <path class="trace" :d="line.path" />
              <circle
                v-for="point in history"
                :key="point.time"
                :cx="point.x"
                :cy="100 - point[line.key]"
                :r="point.time === latest?.time ? 3.4 : 1.45"
                fill="currentColor"
              >
                <title>{{ clock(point.time) }} · {{ line.label }} {{ point[line.key].toFixed(1) }}%</title>
              </circle>
            </g>
          </svg>
          <span v-if="history.length < 2" class="collecting">{{ latest ? '等待下一次采样' : '暂无数据' }}</span>
        </div>
      </template>
    </section>

    <div class="details">
      <div class="row">
        <ArrowDownUp :size="16" />网络收发
        <strong v-if="network" class="net-rates">
          <span class="net-rx" title="实时下行（不含回环）">↓ {{ network.rx }}</span>
          <span class="net-tx" title="实时上行（不含回环）">↑ {{ network.tx }}</span>
        </strong>
        <strong v-else>—</strong>
      </div>
      <div class="row">
        <Activity :size="16" />平均负载（1/5/15m）<strong>{{ loadsText }}</strong>
      </div>
      <div v-if="swapDetail" class="row">
        <HardDrive :size="16" />Swap 交换区<strong>{{ swapDetail }}</strong>
      </div>
      <div class="row">
        <Clock3 :size="16" />已运行<strong>{{ uptime }}</strong>
      </div>

      <button type="button" class="section-title disk-head fold" :aria-expanded="diskOpen"
        :title="diskOpen ? '收起磁盘分区' : '展开磁盘分区'" @click="diskOpen = !diskOpen">
        <HardDrive :size="14" />磁盘分区
        <span v-if="!diskOpen && peakDisk != null" :class="{ failed: peakDisk >= 90 }">最高 {{ peakDisk.toFixed(0) }}%</span>
        <ChevronRight class="caret" :size="15" />
      </button>
      <template v-if="diskOpen">
      <template v-if="latest?.disks?.length">
        <div v-for="d in latest.disks" :key="d.mount" class="disk-item">
          <div class="row disk-row">
            <span class="clip" :title="d.mount + ' (' + d.fsType + ')'">{{ d.mount }}</span>
            <small class="muted">{{ formatKb(d.usedKb) }} / {{ formatKb(d.sizeKb) }}</small>
            <strong :class="{ failed: d.usedPct >= 90 }">{{ d.usedPct.toFixed(0) }}%</strong>
          </div>
          <div class="track" aria-hidden="true">
            <div class="used" :class="{ high: d.usedPct >= 90 }" :style="{ width: d.usedPct + '%' }" />
          </div>
        </div>
      </template>
      <template v-else>
        <div class="row disk-row">
          <span>根分区 /</span>
          <strong :class="{ failed: latest && latest.disk >= 90 }">{{
            latest ? latest.disk.toFixed(0) + '%' : '—'
          }}</strong>
        </div>
        <div class="track" aria-hidden="true">
          <div
            v-if="latest"
            class="used"
            :class="{ high: latest.disk >= 90 }"
            :style="{ width: latest.disk + '%' }"
          />
        </div>
      </template>

      </template>

      <template v-if="latest?.processes?.length || latest?.ports?.length || diagTab === 'services' || diagTab === 'docker'">
        <div class="diag-tools" :class="{ pinned: diagTab === 'services' || diagTab === 'docker' }">
        <div class="section-title diag-head">
          <div class="diag-tabs" role="tablist" aria-label="进程、端口、服务与容器排障">
            <button type="button" role="tab" :aria-selected="diagTab === 'cpu'" title="按 CPU 排序的 Top 进程" @click="diagTab = 'cpu'">
              CPU
            </button>
            <button type="button" role="tab" :aria-selected="diagTab === 'mem'" title="按内存排序的 Top 进程" @click="diagTab = 'mem'">
              内存
            </button>
            <button type="button" role="tab" :aria-selected="diagTab === 'ports'" title="监听端口列表" @click="diagTab = 'ports'">
              <Network :size="12" />端口<span v-if="latest?.ports?.length" class="tab-cnt">{{ latest.ports.length }}</span>
            </button>
            <button type="button" role="tab" :aria-selected="diagTab === 'services'" title="systemd 系统服务" @click="diagTab = 'services'">
              <Settings2 :size="12" />服务
            </button>
            <button type="button" role="tab" :aria-selected="diagTab === 'docker'" title="Docker 容器管理" @click="diagTab = 'docker'">
              <Box :size="12" />容器
            </button>
          </div>
        </div>
        <div class="diag-filter-row row">
          <input
            v-model="procQuery"
            class="diag-filter fill"
            type="search"
            :placeholder="
              diagTab === 'ports'
                ? '筛选端口或服务名（如 8080 / nginx）'
                : diagTab === 'services'
                  ? '筛选 systemd 服务名或描述'
                  : diagTab === 'docker'
                    ? '筛选容器名 / 镜像 / 端口'
                    : '筛选进程名 / PID'
            "
            aria-label="筛选进程、端口、服务或容器"
          />
          <button
            v-if="diagTab === 'services'"
            type="button"
            class="icon"
            title="刷新服务列表"
            :disabled="servicesLoading"
            @click="loadServices"
          >
            <RefreshCw :size="13" :class="{ spin: servicesLoading }" />
          </button>
          <button
            v-if="diagTab === 'docker'"
            type="button"
            class="icon"
            title="刷新容器列表"
            :disabled="dockerLoading"
            @click="loadDocker"
          >
            <RefreshCw :size="13" :class="{ spin: dockerLoading }" />
          </button>
        </div>
          <div v-if="diagTab === 'docker'" class="svc-filters row">
            <button type="button" class="svc-pill" :class="{ active: dockerFilter === 'all' }" @click="dockerFilter = 'all'">
              全部 ({{ containers.length }})
            </button>
            <button type="button" class="svc-pill" :class="{ active: dockerFilter === 'running' }" @click="dockerFilter = 'running'">
              运行中 {{ containers.filter((c) => c.state === 'running').length }}
            </button>
            <button type="button" class="svc-pill" :class="{ active: dockerFilter === 'stopped' }" @click="dockerFilter = 'stopped'">
              已停止 {{ containers.filter((c) => c.state !== 'running').length }}
            </button>
          </div>
          <div v-if="diagTab === 'services'" class="svc-filters row">
            <button
              type="button"
              class="svc-pill"
              :class="{ active: serviceFilter === 'all' }"
              @click="serviceFilter = 'all'"
            >
              全部 ({{ services.length }})
            </button>
            <button
              type="button"
              class="svc-pill"
              :class="{ active: serviceFilter === 'active' }"
              @click="serviceFilter = 'active'"
            >
              运行中 {{ services.filter(s => s.active === 'active').length }}
            </button>
            <button
              type="button"
              class="svc-pill"
              :class="{ active: serviceFilter === 'failed' }"
              @click="serviceFilter = 'failed'"
            >
              异常 {{ services.filter(s => s.active === 'failed').length }}
            </button>
          </div>
        </div>
        <div v-if="diagTab === 'cpu' || diagTab === 'mem'" class="proc-list">
          <div class="proc-head proc-head-act">
            <span>进程</span><span>PID</span><span>CPU</span><span>MEM</span><span />
          </div>
          <div
            v-for="p in shownProcesses"
            :key="p.pid"
            class="proc-row proc-row-act"
            :title="p.user + ' · ' + p.command"
          >
            <span class="clip">{{ p.command }}</span>
            <span class="muted">{{ p.pid }}</span>
            <span class="cpu">{{ p.cpu.toFixed(1) }}%</span>
            <span class="memory">{{ p.mem.toFixed(1) }}%</span>
            <span class="row proc-acts">
              <button
                type="button"
                class="kill-btn"
                :disabled="killingPid === p.pid || p.pid < 2"
                :title="`优雅终止进程 ${p.command} (SIGTERM · PID ${p.pid})`"
                @click="terminateProcess(p, false)"
              >
                <XCircle :size="13" />
              </button>
              <button
                type="button"
                class="kill-btn"
                :disabled="killingPid === p.pid || p.pid < 2"
                :title="`强制结束进程 ${p.command} (SIGKILL -9 · PID ${p.pid})`"
                @click="terminateProcess(p, true)"
              >
                <Skull :size="12" />
              </button>
            </span>
          </div>
          <small v-if="!shownProcesses.length" class="muted">无匹配进程</small>
        </div>
        <div v-else-if="diagTab === 'ports'" class="port-list">
          <div class="port-head"><span>协议</span><span>监听地址</span><span>进程</span></div>
          <div v-for="(pt, idx) in shownPorts" :key="idx + pt.address" class="port-row" :title="pt.process">
            <span class="proto">{{ pt.proto }}</span>
            <span class="clip">{{ pt.address }}</span>
            <span class="clip muted">{{ pt.process || '—' }}</span>
          </div>
          <small v-if="!shownPorts.length" class="muted">未检测到监听端口（或权限受限）</small>
        </div>
        <div v-else-if="diagTab === 'docker'" class="svc-panel">
          <small v-if="dockerLoading && !containers.length" class="muted">正在读取 Docker 容器…</small>
          <small v-if="dockerError" class="failed">{{ dockerError }}</small>
          <div class="svc-list" :aria-busy="dockerLoading">
            <div v-for="c in shownContainers" :key="c.id" class="svc-row" :title="`${c.image}\n${c.status}\n${c.ports}`">
              <div class="svc-info">
                <span class="clip svc-name">{{ c.name }}</span>
                <span class="svc-state" :class="c.state === 'running' ? 'active' : 'inactive'">
                  <i />{{ dockerBusyId === c.id ? '处理中' : c.state === 'running' ? '运行中' : c.state }}
                </span>
              </div>
              <small class="clip muted">{{ c.image }} · {{ c.status }}</small>
              <small v-if="c.ports" class="clip muted">{{ c.ports }}</small>
              <div class="svc-acts row">
                <button
                  v-if="c.state !== 'running'"
                  type="button"
                  class="svc-btn"
                  :disabled="!!dockerBusyId || dockerLoading"
                  @click="controlContainer(c, 'start')"
                >
                  <Play :size="13" />启动
                </button>
                <button
                  v-else
                  type="button"
                  class="svc-btn"
                  :disabled="!!dockerBusyId || dockerLoading"
                  @click="controlContainer(c, 'restart')"
                >
                  <RotateCw :size="13" />重启
                </button>
                <button
                  v-if="c.state === 'running'"
                  type="button"
                  class="svc-btn danger"
                  :disabled="!!dockerBusyId || dockerLoading"
                  @click="controlContainer(c, 'stop')"
                >
                  <Square :size="12" />停止
                </button>
                <button
                  v-if="c.state === 'running'"
                  type="button"
                  class="svc-btn"
                  title="在终端进入容器 Shell"
                  @click="execContainerShell(c)"
                >
                  <Terminal :size="13" />进入
                </button>
                <button
                  type="button"
                  class="svc-btn logs"
                  title="在终端实时追踪容器日志"
                  @click="tailContainerLogs(c)"
                >
                  <ScrollText :size="13" />日志
                </button>
              </div>
            </div>
            <small v-if="!shownContainers.length && !dockerLoading && !dockerError" class="muted">没有匹配的 Docker 容器</small>
          </div>
        </div>
        <div v-else ref="servicePanel" class="svc-panel">
          <small v-if="servicesLoading && !services.length" class="muted">正在读取 systemd 服务…</small>
          <small v-if="servicesError" class="failed">{{ servicesError }}</small>
          <div class="svc-list" :aria-busy="servicesLoading">
            <div v-for="s in shownServices" :key="s.unit" class="svc-row" :title="s.description">
              <div class="svc-info">
                <span class="clip svc-name" :title="s.unit">{{ s.unit.replace(/\.service$/, '') }}</span>
                <span class="svc-state" :class="s.active" :title="s.active + ' · ' + s.sub">
                  <i />{{ serviceBusyUnit === s.unit ? '处理中' : s.active === 'active' ? (s.sub === 'running' ? '运行中' : '已激活') : s.active === 'failed' ? '异常' : s.active === 'inactive' ? '未运行' : s.active }}
                </span>
              </div>
              <small class="clip muted">{{ s.description || s.unit }}</small>
              <div class="svc-acts row">
                <button
                  v-if="s.active !== 'active'"
                  type="button"
                  class="svc-btn"
                  title="启动服务"
                  :disabled="!!serviceBusyUnit || servicesLoading"
                  @click="controlService(s, 'start')"
                >
                  <Play :size="13" />启动
                </button>
                <button
                  v-else
                  type="button"
                  class="svc-btn"
                  title="重启服务 (restart)"
                  :disabled="!!serviceBusyUnit || servicesLoading"
                  @click="controlService(s, 'restart')"
                >
                  <RotateCw :size="13" />重启
                </button>
                <button
                  v-if="s.active === 'active'"
                  type="button"
                  class="svc-btn danger"
                  title="停止服务 (stop)"
                  :disabled="!!serviceBusyUnit || servicesLoading"
                  @click="controlService(s, 'stop')"
                >
                  <Square :size="12" />停止
                </button>
                <button
                  type="button"
                  class="svc-btn logs"
                  title="在终端追踪 journalctl 日志"
                  @click="tailServiceLogs(s.unit)"
                >
                  <ScrollText :size="13" />查看日志
                </button>
              </div>
            </div>
            <small v-if="!shownServices.length && !servicesLoading && !servicesError" class="muted">没有匹配的 systemd 服务</small>
          </div>
        </div>
      </template>
    </div>
  </div>
</template>

<style scoped>
.mini-monitor {
  container-type: inline-size;
  flex: none;
  padding: 8px 10px;
  border-bottom: 1px solid var(--line);
  background: var(--side);
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.mini-top,
.mini-bottom {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.mini-stat {
  display: inline-flex;
  align-items: baseline;
  gap: 4px;
}
.mini-stat small {
  color: var(--muted);
  font-size: 11px;
}
.mini-stat b {
  font-family: var(--mono);
  font-size: 12px;
  font-weight: 650;
}
.mini-more {
  margin-left: auto;
  padding: 2px 6px;
  font-size: 11px;
  color: var(--blue);
  gap: 2px;
}
.mini-btn {
  margin-left: auto;
  width: 22px;
  height: 22px;
}
.monitor {
  min-height: 0;
  min-width: 0;
  flex: 1;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
  overscroll-behavior: contain;
  padding: 12px 12px 18px;
  color: var(--ink);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
}
.monitor :deep(*) { overscroll-behavior: auto; }
.monitor .clip { overflow: clip; }
.sampling,
.status,
.legend,
.failure,
.period,
.row,
.sys-head,
.section-title {
  display: flex;
  align-items: center;
}
.sampling {
  gap: 10px;
  color: var(--muted);
  font-size: 12px;
}
.sampling button,
.row strong {
  margin-left: auto;
}
.sys-card {
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 9px;
  background: var(--side);
  border: 1px solid var(--line);
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 4px;
}
.fold {
  width: 100%;
  min-width: 0;
  justify-content: flex-start;
  text-align: left;
}
.fold .caret { flex: none; color: var(--muted); }
.fold[aria-expanded='true'] .caret { transform: rotate(90deg); }
.fold:hover .caret { color: var(--blue); }
.disk-head.fold { margin-top: 12px; border-radius: 0; padding: 9px 0 3px; }
.disk-head span { margin-left: auto; }
.disk-head > .caret:nth-child(2), .sys-head .caret:nth-child(3) { margin-left: auto; }
.sys-head {
  padding: 0;
  gap: 6px;
  color: var(--blue);
}
.sys-head strong {
  color: var(--ink);
  font-size: 13px;
}
.badge {
  margin-left: auto;
  font: 11px var(--mono);
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--soft);
  color: var(--blue);
}
.sys-line {
  font-size: 12px;
  color: var(--ink);
}
.sys-sub {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
  color: var(--muted);
  font-family: var(--mono);
  overflow-wrap: anywhere;
}
.status,
.legend {
  gap: 7px;
}
.status::before,
.legend::before {
  content: '';
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: currentColor;
}
.live::before {
  background: var(--green);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--green) 14%, transparent);
}
.failed,
.failure {
  color: var(--danger);
}
.failure {
  gap: 8px;
  padding: 10px;
  margin-top: 12px;
  font-size: 12px;
  line-height: 1.6;
  background: color-mix(in srgb, var(--danger) 8%, transparent);
  border-radius: 8px;
  overflow-wrap: anywhere;
}
.failure button {
  margin-left: auto;
  flex: none;
  color: var(--blue);
}
.trend { margin: 9px 0 0; }
.values {
  display: grid;
  grid-template-columns: 1fr 1fr auto;
  width: 100%;
  padding: 3px 0;
  gap: 4px;
  color: var(--muted);
}
.values:hover { background: var(--hover); }
.values[aria-expanded='true'] svg { transform: rotate(90deg); }
.values .legend { gap: 5px; font-weight: 600; font-size: 12px; }
.values strong { font: 600 15px/1.4 var(--mono); color: var(--ink); }
.trend-bar { display: flex; align-items: center; justify-content: space-between; gap: 4px; margin-top: 2px; }
.sub-val { font: 11px/1.35 var(--mono); color: var(--muted); }
.cpu {
  color: var(--blue);
}
.memory {
  color: var(--green);
}
.plot {
  position: relative;
  height: 56px;
  margin: 10px 5px 0 34px;
}
.plot .graph {
  width: 100%;
  height: 100%;
  overflow: visible;
}
.axis,
.collecting {
  color: var(--muted);
  font-size: 11px;
}
.axis {
  position: absolute;
  right: calc(100% + 8px);
  top: -7px;
  bottom: -7px;
  display: flex;
  flex-direction: column;
  align-items: end;
  justify-content: space-between;
}
.collecting {
  position: absolute;
  left: 50%;
  top: 50%;
  transform: translate(-50%, -50%);
  white-space: nowrap;
  padding: 3px 6px;
  background: var(--card);
}
.grid,
.trace {
  fill: none;
  vector-effect: non-scaling-stroke;
}
.grid {
  stroke: var(--line);
  stroke-dasharray: 3 3;
}
.trace {
  stroke: currentColor;
  stroke-width: 2;
  stroke-linejoin: round;
}
.period {
  flex: none;
  padding: 2px;
  background: var(--soft);
  border-radius: 6px;
}
.period button {
  font-size: 11px;
  padding: 2px 7px;
  color: var(--muted);
  border-radius: 4px;
}
.period [aria-pressed='true'] {
  color: var(--blue);
  background: var(--card);
  box-shadow: 0 1px 3px #18275012;
}
.details {
  container-type: inline-size;
  margin-top: 12px;
  border-top: 1px solid var(--line);
}
.row {
  gap: 8px;
  margin-top: 14px;
}
.row svg {
  color: var(--muted);
}
.row strong {
  font-weight: 600;
  font-size: 12px;
}
.section-title {
  gap: 6px;
  margin-top: 18px;
  padding-top: 12px;
  border-top: 1px solid var(--line);
  font-size: 12px;
  font-weight: 600;
  color: var(--sub);
}
.disk-item {
  margin-top: 10px;
}
.disk-row {
  margin-top: 4px;
  font-size: 12px;
}
.disk-row small {
  margin-left: auto;
  font-family: var(--mono);
  font-size: 11px;
}
.disk-row strong {
  margin-left: 8px;
}
.track {
  height: 5px;
  border-radius: 4px;
  overflow: hidden;
  margin-top: 6px;
  background: var(--line);
}
.used {
  background: var(--blue);
  height: 100%;
  border-radius: inherit;
}
.used.high {
  background: var(--danger);
}
.net-rates {
  display: inline-flex;
  gap: 10px;
  font-family: var(--mono, Consolas, monospace);
  font-size: 12px;
}
@container (max-width: 310px) {
  .mini-top, .mini-bottom { gap: 5px; font-size: 11px; white-space: nowrap; }
  .mini-stat { gap: 3px; }
  .mini-stat b, .mini-bottom .net-rates { font-size: 11px; }
  .mini-bottom .net-rates { gap: 6px; }
  .mini-more { padding-inline: 0; }
  .mini-bottom .mini-btn { padding: 0; flex: none; }
}
@container (max-width: 280px) {
  .details .row { gap: 5px; font-size: 12px; flex-wrap: wrap; margin-top: 10px; }
  .details .row strong { font-size: 11px; }
  .details .net-rates { gap: 6px; }
}
.net-rx {
  color: var(--green);
}
.net-tx {
  color: var(--blue);
}
.proc-list {
  margin-top: 8px;
  display: grid;
  gap: 4px;
  font-size: 12px;
  font-family: var(--mono);
}
.proc-head,
.proc-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 54px 48px 48px;
  gap: 6px;
  align-items: center;
}
.proc-head-act,
.proc-row-act {
  grid-template-columns: minmax(0, 1fr) 60px 54px 46px 40px;
}
.proc-acts {
  gap: 2px;
  justify-content: flex-end;
}
.diag-head {
  padding-bottom: 4px;
}
.diag-tabs {
  display: flex;
  align-items: center;
  gap: 2px;
  width: 100%;
  min-width: 0;
  padding: 3px;
  border-radius: 7px;
  background: var(--side);
  border: 1px solid var(--line);
  overflow: hidden;
}
.diag-tabs button {
  flex: 1 1 auto;
  min-width: 0;
  padding: 4px 4px;
  font-size: 11px;
  color: var(--muted);
  gap: 3px;
  white-space: nowrap;
  overflow: hidden;
}
.diag-tabs svg {
  width: 12px;
  height: 12px;
}
.tab-cnt {
  font: 600 10px var(--mono);
  opacity: 0.78;
}
@container (max-width: 310px) {
  .diag-tabs svg { display: none; }
  .diag-tabs button { padding: 4px 2px; }
}
.diag-tabs button[aria-selected='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.diag-filter-row {
  margin-top: 6px;
  gap: 4px;
}
.diag-filter {
  padding: 5px 8px !important;
  font-size: 11.5px;
}
.diag-tools {
  margin-top: 16px;
  padding: 12px 0 10px;
  border-top: 1px solid var(--line);
  background: var(--card);
}
.diag-tools.pinned { position: sticky; top: -12px; z-index: 2; }
.diag-head { margin: 0; padding: 0; border: 0; }
.diag-tabs button { min-height: 27px; }
.diag-filter-row { margin: 9px 0 0; gap: 7px; }
.diag-filter { min-width: 0; height: 31px; }
.svc-filters { margin: 9px 0 0; gap: 5px; flex-wrap: wrap; }
.svc-pill {
  padding: 4px 8px;
  font-size: 11px;
  border-radius: 20px;
  border: 1px solid var(--line);
  color: var(--muted);
}
.svc-pill.active {
  border-color: color-mix(in srgb,var(--blue) 32%,transparent);
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.svc-panel {scroll-margin-top: 145px;}
.svc-list { display: grid; grid-template-columns: minmax(0, 1fr); gap: 9px; }
.svc-row {
  scroll-margin-top: 145px;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 5px;
  padding: 11px;
  border-radius: 10px;
  border: 1px solid var(--line);
  background: var(--side);
}
.svc-row:hover { border-color: color-mix(in srgb,var(--blue) 35%,var(--line)); }
.svc-info { display:flex; align-items:center; gap: 8px; justify-content: space-between; }
.svc-name { font: 600 13px var(--mono); color: var(--ink); }
.svc-state {
  display:inline-flex; gap:5px; align-items:center; flex:none; font-size:11px;
  border-radius: 12px; padding: 2px 7px; color: var(--muted);
  background:color-mix(in srgb,currentColor 10%,transparent);
}
.svc-state i { width:6px; height:6px; background:currentColor; border-radius:50%; }
.svc-state.active { color:var(--green); }
.svc-state.failed { color:var(--danger); }
.svc-row small { font-size:11.5px; line-height:1.5; }
.svc-acts { margin:5px 0 0; gap:6px; flex-wrap:wrap; }
.svc-btn {
  min-height:29px; padding:4px 8px; gap:4px; font-size:11.5px; font-weight:500;
  border-radius:7px; color:var(--ink); background:var(--card); border:1px solid var(--line);
}
.svc-acts .svc-btn svg { color:inherit; }
.svc-btn.logs { margin-left:auto; color:var(--blue); background:var(--soft); border-color:transparent; }
.svc-btn:hover:not(:disabled) { color:var(--blue); border-color:currentColor; }
.svc-btn.danger:hover:not(:disabled) { color:var(--danger); }
.svc-btn:disabled { opacity:0.5; }
.spin {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
.kill-btn {
  width: 20px;
  height: 20px;
  padding: 0;
  color: var(--muted);
}
.kill-btn:hover:not(:disabled) {
  color: var(--danger);
}
.port-list {
  margin-top: 8px;
  display: grid;
  gap: 4px;
  font: 11.5px var(--mono);
}
.port-head,
.port-row {
  display: grid;
  grid-template-columns: 38px minmax(0, 1fr) 74px;
  gap: 6px;
  align-items: center;
}
.port-head {
  font-size: 11px;
  color: var(--muted);
  padding-bottom: 4px;
  border-bottom: 1px solid var(--line);
}
.proto {
  color: var(--blue);
  text-transform: uppercase;
  font-size: 10.5px;
}
.proc-head {
  font-size: 11px;
  color: var(--muted);
  padding-bottom: 4px;
  border-bottom: 1px solid var(--line);
}
.proc-row {
  padding: 2px 0;
}
.proc-head span:not(:first-child),
.proc-row span:not(:first-child) {
  text-align: right;
}
</style>
