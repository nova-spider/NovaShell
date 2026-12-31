import { computed, reactive, shallowRef, watch } from 'vue'

export type AlertSeverity = 'critical' | 'warning' | 'info'

export interface AlertItem {
  id: string
  severity: AlertSeverity
  host: string
  metric: string
  title: string
  detail: string
  time: number
  read: boolean
}

export interface AlertThresholds {
  enabled: boolean
  cpuPct: number
  memPct: number
  diskPct: number
  load: number
  onDisconnect: boolean
  desktopNotify: boolean
}

const THRESHOLD_KEY = 'alertThresholds'
const ALERTS_KEY = 'alertItems'
const COOLDOWN_MS = 60_000

function loadJson<T>(key: string, fallback: T): T {
  try {
    return JSON.parse(localStorage.getItem(key) ?? 'null') ?? fallback
  } catch {
    return fallback
  }
}

const savedRules = loadJson<Partial<AlertThresholds>>(THRESHOLD_KEY, {})
const alertThresholds = reactive<AlertThresholds>({
  enabled: savedRules.enabled ?? true,
  cpuPct: Math.min(99, Math.max(30, Number(savedRules.cpuPct) || 85)),
  memPct: Math.min(99, Math.max(30, Number(savedRules.memPct) || 90)),
  diskPct: Math.min(99, Math.max(50, Number(savedRules.diskPct) || 90)),
  load: Math.min(128, Math.max(1, Number(savedRules.load) || 8)),
  onDisconnect: savedRules.onDisconnect ?? true,
  desktopNotify: savedRules.desktopNotify ?? false,
})

const alerts = shallowRef<AlertItem[]>(
  Array.isArray(loadJson<unknown[]>(ALERTS_KEY, []))
    ? (loadJson<AlertItem[]>(ALERTS_KEY, [])).slice(0, 120)
    : [],
)

const cooldowns = new Map<string, number>()

watch(
  alertThresholds,
  (v) => {
    try {
      localStorage.setItem(THRESHOLD_KEY, JSON.stringify(v))
    } catch {}
  },
  { deep: true },
)

watch(alerts, (v) => {
  try {
    localStorage.setItem(ALERTS_KEY, JSON.stringify(v.slice(0, 120)))
  } catch {}
})

export function pushAlert(
  severity: AlertSeverity,
  host: string,
  metric: string,
  title: string,
  detail: string,
  cooldownKey?: string,
) {
  if (!alertThresholds.enabled) return
  const now = Date.now()
  if (cooldownKey) {
    const last = cooldowns.get(cooldownKey) ?? 0
    if (now - last < COOLDOWN_MS) return
    cooldowns.set(cooldownKey, now)
  }
  const item: AlertItem = {
    id: `${now}-${Math.random().toString(36).slice(2, 7)}`,
    severity,
    host,
    metric,
    title,
    detail,
    time: now,
    read: false,
  }
  alerts.value = [item, ...alerts.value].slice(0, 120)
  if (alertThresholds.desktopNotify && typeof Notification !== 'undefined' && Notification.permission === 'granted') {
    new Notification(`NovaShell 告警 · ${host}`, { body: `${title}：${detail}` })
  }
}

export function evaluateHostMetrics(
  hostKey: string,
  hostLabel: string,
  sample: { cpu: number; memory: number; disk: number; load: number },
) {
  if (!alertThresholds.enabled) return
  if (sample.cpu >= alertThresholds.cpuPct) {
    pushAlert(
      sample.cpu >= 95 ? 'critical' : 'warning',
      hostLabel,
      'CPU',
      'CPU 使用率过高',
      `当前 ${sample.cpu.toFixed(1)}%（阈值 ${alertThresholds.cpuPct}%）`,
      `${hostKey}:cpu`,
    )
  }
  if (sample.memory >= alertThresholds.memPct) {
    pushAlert(
      sample.memory >= 96 ? 'critical' : 'warning',
      hostLabel,
      '内存',
      '内存使用率过高',
      `当前 ${sample.memory.toFixed(1)}%（阈值 ${alertThresholds.memPct}%）`,
      `${hostKey}:mem`,
    )
  }
  if (sample.disk >= alertThresholds.diskPct) {
    pushAlert(
      sample.disk >= 95 ? 'critical' : 'warning',
      hostLabel,
      '磁盘',
      '磁盘空间告警',
      `根分区已用 ${sample.disk.toFixed(0)}%（阈值 ${alertThresholds.diskPct}%）`,
      `${hostKey}:disk`,
    )
  }
  if (sample.load >= alertThresholds.load) {
    pushAlert(
      'warning',
      hostLabel,
      '负载',
      '系统负载偏高',
      `1 分钟负载 ${sample.load.toFixed(2)}（阈值 ${alertThresholds.load}）`,
      `${hostKey}:load`,
    )
  }
}

export function useAlerts() {
  const unreadCount = computed(() => alerts.value.filter((a) => !a.read).length)
  function markAllRead() {
    alerts.value = alerts.value.map((a) => (a.read ? a : { ...a, read: true }))
  }
  function removeAlert(id: string) {
    alerts.value = alerts.value.filter((a) => a.id !== id)
  }
  function clearAlerts() {
    alerts.value = []
    cooldowns.clear()
  }
  return {
    alerts,
    alertThresholds,
    unreadCount,
    markAllRead,
    removeAlert,
    clearAlerts,
  }
}
