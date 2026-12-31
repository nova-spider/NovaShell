<script setup lang="ts">
import { computed, shallowRef } from 'vue'
import { BookmarkPlus, Layers, Play, Trash2 } from 'lucide-vue-next'
import { key, label, type Host, type SceneLayout, type Tab, type WorkspaceScene } from './model'
import Modal from './Modal.vue'

const props = defineProps<{
  scenes: WorkspaceScene[]
  hosts: Host[]
  tabs: (Tab & { slot: string })[]
  currentLayout: SceneLayout
}>()
const emit = defineEmits<{
  close: []
  save: [name: string, hostKeys: string[], layout: SceneLayout]
  restore: [scene: WorkspaceScene]
  remove: [id: string]
}>()

const name = shallowRef('')
const layoutLabels: Record<SceneLayout, string> = {
  single: '单窗格',
  'split-h': '左右分屏',
  'split-v': '上下分屏',
  grid: '四宫格分屏',
}

const currentHostKeys = computed(() => {
  const savedSet = new Set(props.hosts.map(key))
  return props.tabs.filter((t) => !t.local && savedSet.has(key(t))).map(key).slice(0, 8)
})

function hostNameByKey(k: string) {
  const h = props.hosts.find((x) => key(x) === k)
  return h ? label(h) : k
}

function submit() {
  const clean = name.value.trim()
  if (!clean || !currentHostKeys.value.length) return
  emit('save', clean, currentHostKeys.value, props.currentLayout)
  name.value = ''
}
</script>
<template>
  <Modal class="scenes-modal" title="工作区场景快照" @close="emit('close')">
    <template #icon><Layers class="hero-icon" /></template>
    <div class="stack">
      <p class="desc">
        把当前打开的已存主机标签页与分屏布局一键保存为命名场景，随时一键恢复整套运维工作台。
      </p>

      <form class="save-box stack" @submit.prevent="submit">
        <div class="between save-meta">
          <span>可保存会话（最多 8 个）：<strong>{{ currentHostKeys.length }}</strong> 个</span>
          <span class="layout-pill">{{ layoutLabels[currentLayout] }}</span>
        </div>
        <div class="row">
          <input
            v-model.trim="name"
            placeholder="输入场景名称（如：生产巡检四分屏 / 发版监控）"
            maxlength="40"
            :disabled="!currentHostKeys.length"
          />
          <button class="primary" :disabled="!name.trim() || !currentHostKeys.length">
            <BookmarkPlus :size="15" />保存当前工作区
          </button>
        </div>
        <small v-if="!currentHostKeys.length" class="muted">
          提示：请先连接至少 1 台已保存的 Linux 主机后再保存为场景。
        </small>
      </form>

      <div class="divider" />

      <div v-if="!scenes.length" class="empty-scenes">
        <Layers :size="24" />
        <span>暂无已保存的工作区场景</span>
      </div>
      <div v-else class="scene-list">
        <div v-for="s in scenes" :key="s.id" class="scene-card">
          <div class="between">
            <div class="row">
              <strong>{{ s.name }}</strong>
              <span class="layout-pill">{{ layoutLabels[s.layout] }}</span>
            </div>
            <div class="row">
              <button type="button" class="primary restore-btn" @click="emit('restore', s)">
                <Play :size="13" />一键恢复
              </button>
              <button type="button" class="icon danger" title="删除场景" @click="emit('remove', s.id)">
                <Trash2 :size="14" />
              </button>
            </div>
          </div>
          <div class="scene-hosts row">
            <span v-for="(hk,i) in s.hostKeys" :key="i" class="host-tag">{{ hostNameByKey(hk) }}</span>
          </div>
        </div>
      </div>
    </div>
  </Modal>
</template>
<style scoped>
.scenes-modal {
  width: min(540px, 94vw);
}
.desc {
  margin: 0;
  font-size: 12.5px;
  color: var(--muted);
}
.save-box {
  padding: 11px 12px;
  border-radius: 10px;
  background: var(--page);
  border: 1px solid var(--line);
  gap: 8px;
}
.save-meta {
  font-size: 12px;
  color: var(--sub);
}
.layout-pill {
  font-size: 11px;
  padding: 1px 7px;
  border-radius: 99px;
  background: var(--soft);
  color: var(--blue);
}
.empty-scenes {
  display: grid;
  justify-items: center;
  gap: 6px;
  padding: 20px 0;
  color: var(--muted);
  font-size: 12.5px;
}
.scene-list {
  display: grid;
  gap: 8px;
  max-height: 260px;
  overflow: auto;
}
.scene-card {
  padding: 10px 12px;
  border-radius: 10px;
  border: 1px solid var(--line);
  background: var(--page);
  display: grid;
  gap: 8px;
}
.restore-btn {
  padding: 5px 10px;
  font-size: 12px;
}
.scene-hosts {
  gap: 5px;
  flex-wrap: wrap;
}
.host-tag {
  font: 11px var(--mono);
  padding: 2px 7px;
  border-radius: 5px;
  background: var(--card);
  border: 1px solid var(--line);
  color: var(--sub);
}
</style>
