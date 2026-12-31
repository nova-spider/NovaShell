<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { ArrowUpRight, RefreshCw, Download, ShieldCheck, Terminal } from 'lucide-vue-next'
import { askConfirm } from './useConfirm'
import { updates as u, displayVersion, repo, checkUpdate, busy, download, install, toggleAuto, changeChannel, skip } from './useUpdates'

const props = defineProps<{ sessions: number; transferring: () => boolean; save: () => Promise<void>; compact?: boolean }>()
const emit = defineEmits<{ close: [] }>()
const links = [['项目主页', ''], ['发布记录', '/releases'], ['问题反馈', '/issues'], ['GPL 3.0', '/blob/main/LICENSE']]
async function open(path: string) {
  try { await invoke('open_external_url', { url: repo + path }) }
  catch (e) { u.error = String(e) }
}
async function confirmInstall() {
  const transfer = props.transferring()
  if (await askConfirm({
    title: '安装 NovaShell ' + u.info?.version + '？',
    message: '安装将退出程序，请先保存编辑内容。' + (props.sessions ? '当前 ' + props.sessions + ' 个运行中的会话将断开。' : '') +
      (transfer ? '正在进行的文件传输将中止。' : ''),
    detail: '更新将运行 Windows 安装程序。使用绿色版时，可从发布页单独下载绿色版。',
    confirmText: '退出并安装', cancelText: '稍后安装', danger: transfer || !!props.sessions,
  })) {
    await props.save()
    await install()
  }
}
function later() { u.prompt = false; emit('close') }
const size = (bytes: number) => (bytes / 1048576).toFixed(2) + ' MiB'
</script>
<template>
  <section class="updates">
    <div class="between">
      <div class="row"><Terminal class="mark" :size="32" /><div><strong>NovaShell</strong><br><small>当前版本 v{{ displayVersion }}</small></div></div>
      <button v-if="u.phase !== 'ready'" class="secondary" :disabled="busy" @click="checkUpdate()">
        <RefreshCw :size="14" />{{ u.phase === 'checking' ? '正在检查…' : '检查更新' }}
      </button>
    </div>
    <div v-if="!compact" class="options">
      <label class="check"><input type="checkbox" :checked="u.auto" @change="toggleAuto" />每天自动检查更新</label>
      <label class="check"><input type="checkbox" :checked="u.beta" :disabled="busy || u.phase === 'ready'" @change="changeChannel" />接收 Beta 测试版本</label>
      <small>{{ u.beta ? '测试通道（含稳定版）' : '仅稳定版' }} · {{ u.last ? '上次检查 ' + new Date(u.last).toLocaleString() : '尚未成功检查' }}</small>
    </div>
    <div aria-live="polite">
      <p v-if="u.error" class="problem">{{ u.error }}</p>
      <p v-if="u.phase === 'current'">当前通道没有更新版本。</p>
      <div v-if="u.info" class="release">
        <strong>发现新版本 v{{ u.info.version }}</strong>
        <small v-if="u.info.size"> · {{ size(u.info.size) }}</small>
        <pre>{{ u.info.notes || '详细变化请查看发布记录。' }}</pre>
        <div v-if="u.phase === 'downloading'">
          <progress :max="u.total || 1" :value="u.total ? u.received : undefined" />
          <small>下载并验证签名中 · {{ size(u.received) }}{{ u.total ? ' / ' + size(u.total) : '' }}</small>
        </div>
        <div v-if="u.phase === 'ready'" class="row"><ShieldCheck :size="16" />安装包签名已验证</div>
        <div class="row actions">
          <button v-if="u.phase === 'available'" class="link-btn" @click="skip(); if (compact) later()">跳过此版本</button>
          <button v-if="compact" class="secondary" @click="later">稍后提醒</button>
          <button v-if="u.phase === 'available'" class="primary" @click="download"><Download :size="14" />{{ u.error ? '重试下载' : '下载更新' }}</button>
          <button v-if="u.phase === 'ready'" class="primary" @click="confirmInstall">立即安装</button>
        </div>
      </div>
    </div>
    <footer><button v-for="[text,path] in links" :key="text" class="link-btn" @click="open(path)">{{ text }}<ArrowUpRight :size="12" /></button></footer>
  </section>
</template>
<style scoped>
.updates,.options {display:grid;gap:14px;min-width:0}
.mark,.release strong {color:var(--blue)}
.options,.release {padding:14px;background:var(--page);border:1px solid var(--line);border-radius:10px}
small {color:var(--muted)}
pre,.problem {font:inherit;line-height:1.65;overflow-wrap:anywhere;white-space:pre-wrap;max-height:155px;overflow:auto}
.problem {color:var(--red,#ce4545)}
.actions {justify-content:flex-end;margin-top:10px}
progress {width:100%;accent-color:var(--blue)}
footer {display:flex;justify-content:space-between;flex-wrap:wrap;border-top:1px solid var(--line);padding-top:12px}
footer button {display:inline-flex;align-items:center;gap:3px}
</style>
