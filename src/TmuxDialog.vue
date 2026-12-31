<script setup lang="ts">
import { onMounted, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Layers, Play, Plus, RefreshCw, UserCheck } from 'lucide-vue-next'
import Modal from './Modal.vue'

interface TmuxSession {
  name: string
  windows: number
  attached: boolean
  activity: number
}
interface TmuxStatus {
  installed: boolean
  sessions: TmuxSession[]
}

const props = defineProps<{ id: string; hostLabel: string }>()
const emit = defineEmits<{
  close: []
  run: [command: string, sessionName: string]
}>()

const loading = shallowRef(true)
const status = shallowRef<TmuxStatus>()
const error = shallowRef('')
const newName = shallowRef('work')

async function refresh() {
  loading.value = true
  error.value = ''
  try {
    status.value = await invoke<TmuxStatus>('tmux_list', { id: props.id })
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

function validName(name: string) {
  return /^[a-zA-Z0-9_.\-]{1,48}$/.test(name)
}

function attach(name: string, detachOthers: boolean) {
  if (!validName(name)) return
  const cmd = detachOthers ? `tmux attach-session -d -t '${name}'` : `tmux attach-session -t '${name}'`
  emit('run', cmd, name)
}

function createSession() {
  const name = newName.value.trim()
  if (!validName(name)) {
    error.value = '会话名仅支持字母、数字、下划线、点或短横线（1-48 字符）'
    return
  }
  emit('run', `tmux new-session -A -s '${name}'`, name)
}

function formatActivity(ts: number) {
  if (!ts) return ''
  return new Date(ts * 1000).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  })
}

onMounted(refresh)
</script>

<template>
  <Modal class="tmux-modal" :title="`远端 tmux 会话 · ${hostLabel}`" @close="emit('close')">
    <template #icon><Layers class="hero-icon" /></template>

    <div class="between tmux-head">
      <small>断网不掉任务：创建或接管远端 tmux 持久化会话</small>
      <button type="button" class="secondary" :disabled="loading" @click="refresh">
        <RefreshCw :size="14" />刷新
      </button>
    </div>

    <p v-if="loading" class="tmux-state">正在检测远端 tmux 会话…</p>
    <p v-else-if="error" class="error" role="alert">{{ error }}</p>
    <div v-else-if="status && !status.installed" class="tmux-empty">
      <strong>远端服务器未安装 tmux</strong>
      <small>可通过 <code>apt install tmux</code> 或 <code>yum install tmux</code> 安装后使用断线续接能力。</small>
    </div>
    <template v-else-if="status">
      <form class="row tmux-new" @submit.prevent="createSession">
        <input
          v-model.trim="newName"
          placeholder="新建或接入会话名（如 work）"
          aria-label="tmux 会话名"
          maxlength="48"
          spellcheck="false"
        />
        <button class="primary"><Plus :size="15" />新建 / 接入</button>
      </form>

      <div v-if="!status.sessions.length" class="tmux-empty">
        <strong>当前没有运行中的 tmux 会话</strong>
        <small>在上方输入名称即可立即创建，后续网络波动断线后可一键接回。</small>
      </div>
      <div v-else class="tmux-list">
        <div v-for="s in status.sessions" :key="s.name" class="tmux-row between">
          <div class="tmux-info">
            <div class="row">
              <strong>{{ s.name }}</strong>
              <span class="pill" :class="{ attached: s.attached }">
                {{ s.attached ? '已连接' : '后台运行' }}
              </span>
            </div>
            <small>{{ s.windows }} 个窗口<template v-if="s.activity"> · 最近活跃 {{ formatActivity(s.activity) }}</template></small>
          </div>
          <div class="row">
            <button type="button" class="secondary" title="接入此会话" @click="attach(s.name, false)">
              <Play :size="14" />接入
            </button>
            <button
              v-if="s.attached"
              type="button"
              class="secondary"
              title="断开其他客户端并独占接管"
              @click="attach(s.name, true)"
            >
              <UserCheck :size="14" />接管
            </button>
          </div>
        </div>
      </div>
    </template>
  </Modal>
</template>

<style scoped>
.tmux-modal {
  width: min(500px, 94vw);
}
.tmux-head {
  margin-bottom: 12px;
}
.tmux-new {
  margin-bottom: 14px;
}
.tmux-state {
  padding: 18px 0;
  text-align: center;
}
.tmux-empty {
  padding: 20px 12px;
  border-radius: 10px;
  background: var(--page);
  border: 1px dashed var(--line);
  display: grid;
  justify-items: center;
  gap: 6px;
  text-align: center;
}
.tmux-list {
  display: grid;
  gap: 8px;
}
.tmux-row {
  padding: 10px 12px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
  gap: 10px;
}
.tmux-info {
  display: grid;
  gap: 4px;
  min-width: 0;
}
.pill {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  background: var(--hover);
  color: var(--muted);
}
.pill.attached {
  background: color-mix(in srgb, var(--green) 16%, transparent);
  color: var(--green);
}
</style>
