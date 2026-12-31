<script setup lang="ts">
import { computed, onMounted, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Copy, FileDiff, Loader2 } from 'lucide-vue-next'
import { computeLineDiff, formatUnifiedDiff, type DiffResult } from './diff'
import Modal from './Modal.vue'

export interface RemoteDiffRef {
  id: string
  hostLabel: string
  path: string
  name: string
}

const props = defineProps<{
  left: RemoteDiffRef
  right: RemoteDiffRef
}>()
const emit = defineEmits<{
  close: []
  notify: [text: string]
}>()

const loading = shallowRef(true)
const error = shallowRef('')
const onlyChanges = shallowRef(false)
const diff = shallowRef<DiffResult>()

const leftFull = computed(() => `${props.left.hostLabel}:${props.left.path === '/' ? '' : props.left.path}/${props.left.name}`)
const rightFull = computed(
  () => `${props.right.hostLabel}:${props.right.path === '/' ? '' : props.right.path}/${props.right.name}`,
)

const visibleRows = computed(() => {
  const d = diff.value
  if (!d) return []
  if (!onlyChanges.value) return d.rows
  // Keep 2 lines of context around each changed hunk
  const keep = new Set<number>()
  d.rows.forEach((r, i) => {
    if (r.kind !== 'same') {
      for (let k = Math.max(0, i - 2); k <= Math.min(d.rows.length - 1, i + 2); k++) keep.add(k)
    }
  })
  return d.rows.filter((_, i) => keep.has(i))
})

async function load() {
  loading.value = true
  error.value = ''
  try {
    const [leftText, rightText] = await Promise.all([
      invoke<string>('sftp_read_text', { id: props.left.id, path: props.left.path, name: props.left.name }),
      invoke<string>('sftp_read_text', { id: props.right.id, path: props.right.path, name: props.right.name }),
    ])
    diff.value = computeLineDiff(leftText, rightText)
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function copyPatch() {
  if (!diff.value) return
  try {
    await navigator.clipboard.writeText(formatUnifiedDiff(leftFull.value, rightFull.value, diff.value))
    emit('notify', '已复制 Diff 差异内容')
  } catch {
    error.value = '无法写入剪贴板'
  }
}

onMounted(() => void load())
</script>
<template>
  <Modal class="diff-modal" title="远端配置文件差异对比 (Diff)" @close="emit('close')">
    <template #icon><FileDiff class="hero-icon" /></template>
    <div class="diff-targets">
      <div class="target-chip left-chip clip" :title="leftFull"><strong>基准</strong>{{ leftFull }}</div>
      <div class="target-chip right-chip clip" :title="rightFull"><strong>目标</strong>{{ rightFull }}</div>
    </div>

    <div v-if="loading" class="diff-state row"><Loader2 :size="16" class="spin" />正在通过 SFTP 读取两个文件…</div>
    <p v-else-if="error" class="error" role="alert">{{ error }}</p>
    <template v-else-if="diff">
      <div class="diff-toolbar between">
        <div class="row stats">
          <span class="stat add">+{{ diff.added }} 新增</span>
          <span class="stat del">-{{ diff.removed }} 删除</span>
          <span class="stat same">{{ diff.unchanged }} 行一致</span>
          <span v-if="!diff.added && !diff.removed" class="stat identical">文件内容完全一致</span>
        </div>
        <div class="row">
          <label class="check"><input type="checkbox" v-model="onlyChanges" />仅看差异及上下文</label>
          <button type="button" class="secondary copy-btn" @click="copyPatch"><Copy :size="13" />复制 Diff</button>
        </div>
      </div>

      <div class="diff-view" role="region" aria-label="行级差异对比">
        <div v-if="!visibleRows.length" class="diff-empty">两个文件没有任何差异</div>
        <div v-for="(r, idx) in visibleRows" :key="idx" class="diff-line" :class="r.kind">
          <span class="ln">{{ r.leftLine ?? '' }}</span>
          <span class="ln">{{ r.rightLine ?? '' }}</span>
          <span class="sign">{{ r.kind === 'add' ? '+' : r.kind === 'del' ? '-' : ' ' }}</span>
          <code class="code">{{ r.text }}</code>
        </div>
      </div>
    </template>
  </Modal>
</template>
<style scoped>
.diff-modal {
  width: min(920px, 95vw);
}
.diff-targets {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
  margin-bottom: 10px;
}
.target-chip {
  font: 11.5px var(--mono);
  padding: 6px 9px;
  border-radius: 7px;
  background: var(--page);
  border: 1px solid var(--line);
  color: var(--sub);
}
.target-chip strong {
  margin-right: 6px;
  font-family: inherit;
  padding: 1px 5px;
  border-radius: 4px;
  font-size: 10.5px;
}
.left-chip strong {
  background: color-mix(in srgb, var(--danger) 15%, transparent);
  color: var(--danger);
}
.right-chip strong {
  background: color-mix(in srgb, var(--green) 15%, transparent);
  color: var(--green);
}
.diff-state {
  padding: 28px 0;
  justify-content: center;
  color: var(--muted);
}
.diff-toolbar {
  gap: 10px;
  margin-bottom: 8px;
  flex-wrap: wrap;
}
.stats {
  gap: 6px;
  font: 11.5px var(--mono);
}
.stat {
  padding: 2px 7px;
  border-radius: 99px;
}
.stat.add {
  background: color-mix(in srgb, var(--green) 15%, transparent);
  color: var(--green);
}
.stat.del {
  background: color-mix(in srgb, var(--danger) 15%, transparent);
  color: var(--danger);
}
.stat.same {
  background: var(--page);
  color: var(--muted);
}
.stat.identical {
  background: var(--soft);
  color: var(--blue);
}
.copy-btn {
  padding: 4px 9px;
  font-size: 12px;
}
.diff-view {
  max-height: 58vh;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 9px;
  background: var(--field);
  font: 12px/1.55 var(--mono);
  user-select: text;
}
.diff-empty {
  padding: 24px;
  text-align: center;
  color: var(--muted);
}
.diff-line {
  display: grid;
  grid-template-columns: 44px 44px 18px minmax(0, 1fr);
  padding: 0 8px 0 0;
  white-space: pre;
}
.diff-line.add {
  background: color-mix(in srgb, var(--green) 14%, transparent);
}
.diff-line.del {
  background: color-mix(in srgb, var(--danger) 14%, transparent);
}
.ln {
  text-align: right;
  padding-right: 7px;
  color: var(--muted);
  user-select: none;
  border-right: 1px solid var(--line);
  font-size: 11px;
}
.sign {
  text-align: center;
  user-select: none;
  font-weight: 700;
}
.diff-line.add .sign {
  color: var(--green);
}
.diff-line.del .sign {
  color: var(--danger);
}
.code {
  overflow-x: visible;
  font: inherit;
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
