<script setup lang="ts">
import { onBeforeUnmount, onMounted, reactive, shallowRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ArrowRightLeft, Cable, Globe, Plus, RefreshCw, Square, X } from 'lucide-vue-next'
import type { TunnelKind, TunnelSpec, TunnelStatus } from './model'

const props = defineProps<{ id: string; active: boolean }>()
const emit = defineEmits<{ notify: [text: string] }>()

const tunnels = shallowRef<TunnelStatus[]>([])
const loading = shallowRef(false)
const creating = shallowRef(false)
const error = shallowRef('')
const form = reactive<TunnelSpec>({
  kind: 'local',
  localPort: 8080,
  remotePort: 9090,
  targetHost: '127.0.0.1',
  targetPort: 80,
})

let timer = 0
let disposed = false

function formatBytes(n: number) {
  const units = ['B', 'KiB', 'MiB', 'GiB']
  let i = 0
  let v = n
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(i && v < 10 ? 1 : 0)} ${units[i]}`
}

function kindLabel(kind: TunnelKind) {
  if (kind === 'local') return '本地 -L'
  if (kind === 'remote') return '远端 -R'
  return 'SOCKS5 -D'
}

async function refresh() {
  const reqId = props.id
  if (disposed || !reqId) return
  loading.value = true
  try {
    const list = await invoke<TunnelStatus[]>('tunnel_list', { id: reqId })
    if (!disposed && props.id === reqId) tunnels.value = list
  } catch (e) {
    if (!disposed && props.id === reqId) error.value = String(e)
  } finally {
    if (props.id === reqId) loading.value = false
  }
}

async function addTunnel() {
  if (creating.value) return
  creating.value = true
  error.value = ''
  try {
    const spec: TunnelSpec = {
      kind: form.kind,
      localPort: form.kind === 'remote' ? 0 : Number(form.localPort) || 0,
      remotePort: form.kind === 'remote' ? Number(form.remotePort) || 0 : 0,
      targetHost: form.kind === 'socks5' ? '' : form.targetHost.trim() || '127.0.0.1',
      targetPort: form.kind === 'socks5' ? 0 : Number(form.targetPort) || 0,
    }
    const created = await invoke<TunnelStatus>('tunnel_start', { id: props.id, spec })
    tunnels.value = [...tunnels.value, created]
    emit('notify', `隧道已启动：${created.bindAddr}`)
  } catch (e) {
    error.value = String(e)
  } finally {
    creating.value = false
  }
}

async function stopTunnel(tunnelId: string) {
  error.value = ''
  try {
    await invoke('tunnel_stop', { id: props.id, tunnelId })
    tunnels.value = tunnels.value.filter((t) => t.id !== tunnelId)
    emit('notify', '隧道已停止')
  } catch (e) {
    error.value = String(e)
  }
}

function schedule() {
  window.clearInterval(timer)
  if (!props.active || disposed) return
  if (!document.hidden) void refresh()
  timer = window.setInterval(() => {
    if (props.active && !disposed && !document.hidden) void refresh()
  }, 2500)
}

watch(
  () => props.id,
  () => {
    tunnels.value = []
    error.value = ''
  },
)
watch([() => props.id, () => props.active], schedule, { immediate: true })
onMounted(schedule)
onBeforeUnmount(() => {
  disposed = true
  window.clearInterval(timer)
})
</script>

<template>
  <div class="tunnels">
    <form class="tunnel-form" @submit.prevent="addTunnel">
      <div class="row form-head">
        <strong>新建原生隧道</strong>
        <div class="fill" />
        <button type="button" class="icon" title="刷新状态" :disabled="loading" @click="refresh">
          <RefreshCw />
        </button>
      </div>
      <div class="kind-bar" role="group" aria-label="隧道类型">
        <button type="button" :aria-pressed="form.kind === 'local'" @click="form.kind = 'local'">
          本地 -L
        </button>
        <button type="button" :aria-pressed="form.kind === 'remote'" @click="form.kind = 'remote'">
          远端 -R
        </button>
        <button type="button" :aria-pressed="form.kind === 'socks5'" @click="form.kind = 'socks5'">
          SOCKS5 -D
        </button>
      </div>
      <div v-if="form.kind === 'local'" class="grid-3">
        <label class="mini-field">
          <span>本地端口</span>
          <input type="number" v-model.number="form.localPort" min="1" max="65535" required />
        </label>
        <label class="mini-field">
          <span>目标主机</span>
          <input v-model.trim="form.targetHost" placeholder="127.0.0.1" required spellcheck="false" />
        </label>
        <label class="mini-field">
          <span>目标端口</span>
          <input type="number" v-model.number="form.targetPort" min="1" max="65535" required />
        </label>
      </div>
      <div v-else-if="form.kind === 'remote'" class="grid-3">
        <label class="mini-field">
          <span>远端端口</span>
          <input type="number" v-model.number="form.remotePort" min="1" max="65535" required />
        </label>
        <label class="mini-field">
          <span>本地目标</span>
          <input v-model.trim="form.targetHost" placeholder="127.0.0.1" required spellcheck="false" />
        </label>
        <label class="mini-field">
          <span>本地端口</span>
          <input type="number" v-model.number="form.targetPort" min="1" max="65535" required />
        </label>
      </div>
      <div v-else class="grid-socks">
        <label class="mini-field">
          <span>本地 SOCKS5 端口（仅 127.0.0.1）</span>
          <input type="number" v-model.number="form.localPort" min="1" max="65535" required />
        </label>
      </div>
      <button class="primary start-btn" :disabled="creating">
        <Plus :size="15" />{{ creating ? '启动中…' : '启动隧道' }}
      </button>
      <div v-if="error" class="tunnel-error row" role="alert">
        <span class="fill">{{ error }}</span>
        <button type="button" class="icon" @click="error = ''"><X /></button>
      </div>
    </form>

    <div class="tunnel-list">
      <div v-if="!tunnels.length" class="tunnel-empty">
        <Cable :size="28" />
        <strong>暂无活动隧道</strong>
        <small>支持本地端口转发 (-L)、远端端口转发 (-R) 与动态 SOCKS5 (-D)，关闭会话时自动释放端口。</small>
      </div>
      <div v-for="t in tunnels" :key="t.id" class="tunnel-card">
        <div class="between">
          <span class="badge" :class="t.kind">
            <Globe v-if="t.kind === 'socks5'" :size="12" /><ArrowRightLeft v-else :size="12" />
            {{ kindLabel(t.kind) }}
          </span>
          <button
            type="button"
            class="icon danger"
            title="停止隧道"
            aria-label="停止隧道"
            @click="stopTunnel(t.id)"
          >
            <Square :size="14" />
          </button>
        </div>
        <div class="route">
          <code>{{ t.bindAddr }}</code>
          <span>→</span>
          <code>{{ t.target }}</code>
        </div>
        <div class="between stats">
          <span>活动 {{ t.activeConns }} · 累计 {{ t.totalConns }}</span>
          <span>↑ {{ formatBytes(t.bytesTx) }} ↓ {{ formatBytes(t.bytesRx) }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.tunnels {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 10px;
  gap: 10px;
  overflow: auto;
}
.tunnel-form {
  display: grid;
  gap: 8px;
  padding: 10px;
  border-radius: 10px;
  background: var(--page);
  border: 1px solid var(--line);
}
.form-head {
  font-size: 12.5px;
}
.kind-bar {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 4px;
  background: var(--side);
  padding: 3px;
  border-radius: 8px;
  border: 1px solid var(--line);
}
.kind-bar button {
  padding: 5px 4px;
  font-size: 11.5px;
  color: var(--muted);
}
.kind-bar button[aria-pressed='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.grid-3 {
  display: grid;
  grid-template-columns: 74px minmax(0, 1fr) 74px;
  gap: 6px;
}
.grid-socks {
  display: grid;
}
.mini-field {
  display: grid;
  gap: 4px;
  font-size: 11px;
  color: var(--sub);
}
.mini-field input {
  padding: 6px 7px;
  font-size: 12px;
}
.start-btn {
  padding: 7px 10px;
  font-size: 12.5px;
}
.tunnel-error {
  padding: 6px 8px;
  border-radius: 7px;
  background: color-mix(in srgb, var(--danger) 12%, transparent);
  color: var(--danger);
  font-size: 12px;
}
.tunnel-list {
  display: grid;
  gap: 8px;
  align-content: start;
}
.tunnel-empty {
  text-align: center;
  padding: 26px 12px;
  display: grid;
  justify-items: center;
  gap: 8px;
  color: var(--muted);
}
.tunnel-empty small {
  line-height: 1.5;
}
.tunnel-card {
  padding: 9px 10px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
  display: grid;
  gap: 6px;
}
.badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  background: var(--soft);
  color: var(--blue);
}
.badge.socks5 {
  background: color-mix(in srgb, var(--green) 16%, transparent);
  color: var(--green);
}
.route {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 11.5px;
}
.stats {
  font-size: 11px;
  color: var(--muted);
  font-family: var(--mono);
}
</style>
