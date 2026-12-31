<script setup lang="ts">
import { onMounted, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { History } from 'lucide-vue-next'
import type { RemoteText } from './model'
import HistoryCode from './HistoryCode.vue'
import { askConfirm } from './useConfirm'
import Modal from './Modal.vue'

type Version = { name: string; timestamp: number; size: number }
const props = defineProps<{ file: RemoteText; current: string; dirty: boolean }>()
const emit = defineEmits<{ close: []; restore: [text: string] }>()
const versions = shallowRef<Version[]>([])
const selected = shallowRef<Version>()
const text = shallowRef<string>()
const compare = shallowRef(false)
const loading = shallowRef(true)
const error = shallowRef('')
const hideVersions = shallowRef(false)

async function select(version: Version) {
  selected.value = version
  text.value = undefined
  error.value = ''
  try {
    const data = await invoke<string>('sftp_read_text', { ...props.file, name: version.name })
    if (selected.value === version) text.value = data
  } catch (e) {
    if (selected.value === version) error.value = String(e)
  }
}
onMounted(async () => {
  try {
    versions.value = await invoke<Version[]>('sftp_history', { ...props.file })
    if (versions.value.length) void select(versions.value[0])
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
})
async function restore() {
  const draft = text.value
  if (draft === undefined) return
  if (props.dirty && !await askConfirm({
    title: '替换当前草稿',
    message: '当前未保存的修改将丢失。远端文件会保持不变，直到你再次保存。',
    confirmText: '替换草稿',
    danger: true,
  })) return
  emit('restore', draft)
}
</script>

<template>
  <Modal class="history" title="历史版本" @close="emit('close')">
    <template #icon><History /></template>
    <code class="filename">{{ file.name }}</code>
    <p v-if="loading">正在读取历史版本…</p>
    <p v-else-if="!versions.length && !error">暂无历史版本。覆盖保存时会在同一目录保留修改前的文件。</p>
    <div v-if="versions.length" class="viewer" :class="{ wide: hideVersions }">
      <div v-show="!hideVersions" class="versions" aria-label="版本列表">
        <button v-for="v in versions" :key="v.name" :title="v.name"
          :aria-pressed="selected === v" @click="select(v)">
          <strong>{{ new Date(v.timestamp).toLocaleString('zh-CN', { hour12: false }) }}</strong>
          <small>{{ v.size.toLocaleString() }} B · {{ v.name.startsWith('.novashell-') ? '旧版备份' : v.name.slice(v.name.lastIndexOf('.') + 1) }}</small>
        </button>
      </div>
      <section>
        <div class="row">
          <button :aria-pressed="!compare" @click="compare = false">内容预览</button>
          <button :aria-pressed="compare" @click="compare = true">与当前{{ dirty ? '草稿' : '内容' }}对比</button>
          <button class="toggle-list" @click="hideVersions = !hideVersions">{{ hideVersions ? '显示版本列表' : '收起版本列表' }}</button>
        </div>
        <code class="filename" :title="selected?.name">{{ selected?.name }}</code>
        <p v-if="error" role="alert" class="error">{{ error }}</p>
        <p v-else-if="text === undefined">正在读取…</p>
        <HistoryCode v-else :key="selected?.name + String(compare)" :before="text" :after="compare ? current : undefined" :dirty="dirty" />
      </section>
    </div>
    <p v-else-if="error" class="error" role="alert">{{ error }}</p>
    <div class="actions">
      <small>恢复后需保存才会写回远端</small>
      <button class="secondary" @click="emit('close')">返回编辑</button>
      <button class="primary" :disabled="text === undefined || text === current" @click="restore">恢复到草稿</button>
    </div>
  </Modal>
</template>

<style scoped>
.history { width: min(1580px, 96vw); }
.filename { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--sub); }
.viewer { display: grid; grid-template-columns: 188px minmax(0, 1fr); height: clamp(270px, 66vh, calc(91vh - 184px)); margin: 14px 0; gap: 14px; }
.viewer.wide { grid-template-columns: minmax(0, 1fr); }
.toggle-list { margin-left: auto; color: var(--blue); font-size: 12px; }
.versions { overflow: auto; border: 1px solid var(--line); border-radius: 8px; }
.versions button { display: grid; width: 100%; justify-content: start; text-align: left; padding: 12px; gap: 4px; height: auto; }
small { color: var(--muted); }
button[aria-pressed="true"] { background: var(--soft); color: var(--blue); }
section { display: flex; flex-direction: column; min-height: 0; gap: 8px; }
.actions small { margin-right: auto; }
</style>
