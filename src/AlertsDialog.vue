<script setup lang="ts">
import { shallowRef } from 'vue'
import { AlertTriangle, Bell, CheckCheck, Info, Sliders, Trash2, X, XCircle } from 'lucide-vue-next'
import Modal from './Modal.vue'
import { useAlerts } from './useAlerts'

const emit = defineEmits<{ close: [] }>()
const { alerts, alertThresholds, unreadCount, markAllRead, removeAlert, clearAlerts } = useAlerts()
const tab = shallowRef<'events' | 'rules'>('events')

function formatClock(ms: number) {
  return new Date(ms).toLocaleString('zh-CN', { hour12: false })
}
</script>

<template>
  <Modal class="alerts-modal" title="告警中心" @close="emit('close')">
    <template #icon><Bell class="hero-icon" /></template>

    <div class="alert-tabs" role="tablist">
      <button type="button" role="tab" :aria-selected="tab === 'events'" @click="tab = 'events'">
        <Bell :size="14" />告警事件 ({{ alerts.length }}<template v-if="unreadCount"> · 未读 {{ unreadCount }}</template>)
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'rules'" @click="tab = 'rules'">
        <Sliders :size="14" />阈值与通知规则
      </button>
    </div>

    <template v-if="tab === 'events'">
      <div class="between bar">
        <small>同一主机的同类指标在 60 秒内自动去重，防止重复刷屏。</small>
        <div class="row">
          <button type="button" class="secondary mini" :disabled="!unreadCount" @click="markAllRead">
            <CheckCheck :size="13" />全部已读
          </button>
          <button type="button" class="secondary danger mini" :disabled="!alerts.length" @click="clearAlerts">
            <Trash2 :size="13" />清空
          </button>
        </div>
      </div>

      <div class="event-list">
        <p v-if="!alerts.length" class="empty">当前没有告警记录，所有已监控主机运行正常。</p>
        <div
          v-for="item in alerts"
          :key="item.id"
          class="event-row"
          :class="[item.severity, { unread: !item.read }]"
        >
          <XCircle v-if="item.severity === 'critical'" :size="16" class="sev-icon" />
          <AlertTriangle v-else-if="item.severity === 'warning'" :size="16" class="sev-icon" />
          <Info v-else :size="16" class="sev-icon" />
          <div class="fill clip">
            <div class="between">
              <strong class="clip">{{ item.host }} · {{ item.title }}</strong>
              <small class="muted">{{ formatClock(item.time) }}</small>
            </div>
            <div class="detail">{{ item.detail }}</div>
          </div>
          <button type="button" class="icon" title="移除此条" @click="removeAlert(item.id)">
            <X :size="13" />
          </button>
        </div>
      </div>
    </template>

    <template v-else>
      <div class="stack rules-body">
        <label class="check">
          <input type="checkbox" v-model="alertThresholds.enabled" />启用实时运维告警监控
        </label>
        <div class="rule-grid">
          <label class="field">
            <span>CPU 告警阈值 (%)</span>
            <input type="number" min="30" max="99" v-model.number="alertThresholds.cpuPct" />
          </label>
          <label class="field">
            <span>内存告警阈值 (%)</span>
            <input type="number" min="30" max="99" v-model.number="alertThresholds.memPct" />
          </label>
          <label class="field">
            <span>磁盘占用阈值 (%)</span>
            <input type="number" min="50" max="99" v-model.number="alertThresholds.diskPct" />
          </label>
          <label class="field">
            <span>1 分钟系统负载阈值</span>
            <input type="number" min="1" max="128" step="0.5" v-model.number="alertThresholds.load" />
          </label>
        </div>
        <label class="check">
          <input type="checkbox" v-model="alertThresholds.onDisconnect" />SSH 会话意外中断时记录告警事件
        </label>
        <label class="check">
          <input type="checkbox" v-model="alertThresholds.desktopNotify" />触发告警时同时发送系统桌面通知
        </label>
      </div>
    </template>
  </Modal>
</template>

<style scoped>
.alerts-modal { width: min(640px, 94vw); }
.alert-tabs {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 4px;
  padding: 4px;
  border-radius: 9px;
  background: var(--page);
  margin-bottom: 12px;
}
.alert-tabs button { padding: 6px 8px; font-size: 12.5px; color: var(--muted); }
.alert-tabs button[aria-selected='true'] { background: var(--card); color: var(--blue); font-weight: 600; }
.bar { margin-bottom: 10px; gap: 8px; }
.mini { padding: 4px 8px; font-size: 12px; }
.event-list {
  max-height: 360px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 9px;
  background: var(--field);
}
.event-row {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border-bottom: 1px solid var(--line);
}
.event-row:last-child { border-bottom: none; }
.event-row.unread { background: color-mix(in srgb, var(--accent) 6%, transparent); }
.event-row.critical .sev-icon { color: var(--danger); }
.event-row.warning .sev-icon { color: var(--warn); }
.event-row.info .sev-icon { color: var(--blue); }
.sev-icon { margin-top: 2px; flex: none; }
.detail { font-size: 12px; color: var(--sub); margin-top: 2px; }
.empty { text-align: center; padding: 28px 16px; color: var(--muted); font-size: 12.5px; }
.rules-body { gap: 12px; }
.rule-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
</style>
