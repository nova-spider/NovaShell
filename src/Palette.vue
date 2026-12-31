<script setup lang="ts">
import { computed, shallowRef, watch } from 'vue'
import { ChevronRight, Search } from 'lucide-vue-next'
import type { Host, Tab } from './model'
import { label, endpoint } from './model'
import Modal from './Modal.vue'
const props = defineProps<{ hosts: Host[]; tabs: (Tab & { slot: string })[] }>()
const emit = defineEmits<{
  connect: [h: Host]
  switch: [slot: string]
  close: []
  choose: [key: 'create' | 'commands' | 'settings' | 'transfer' | 'keys' | 'batch' | 'scenes' | 'lock']
}>()
const actions = [
  { key: 'create', name: '新建连接' },
  { key: 'scenes', name: '工作区场景快照 / 一键恢复' },
  { key: 'commands', name: '快捷命令' },
  { key: 'keys', name: 'SSH 密钥管理 / 一键部署公钥' },
  { key: 'batch', name: '多机批量巡检执行' },
  { key: 'transfer', name: '导入导出 / 加密迁移包' },
  { key: 'settings', name: '偏好设置' },
  { key: 'lock', name: '锁定工作区 (Ctrl+Shift+L)' },
] as const
const query = shallowRef(''),
  index = shallowRef(0)
const results = computed(() =>
  [
    ...props.tabs.map((t) => ({
      name: label(t),
      hint: '切换 · ' + endpoint(t),
      run: () => emit('switch', t.slot),
    })),
    ...actions.map((a) => ({ name: a.name, hint: '操作', run: () => emit('choose', a.key) })),
    ...props.hosts.map((h) => ({
      name: label(h),
      hint: endpoint(h),
      run: () => emit('connect', h),
    })),
  ]
    .filter((a) => (a.name + ' ' + a.hint).toLowerCase().includes(query.value.toLowerCase()))
    .slice(0, 100),
)
watch(query, () => (index.value = 0))
function move(by: number) {
  const count = results.value.length
  if (!count) return
  index.value = (index.value + count + by) % count
  document.getElementById('act-' + index.value)?.scrollIntoView({ block: 'nearest' })
}
</script>
<template>
  <Modal title="命令面板" @close="emit('close')">
    <template #icon><Search class="hero-icon" /></template>
    <input
      v-model.trim="query"
      placeholder="搜索主机、会话和操作"
      autofocus
      @keydown.down.prevent="move(1)"
      @keydown.up.prevent="move(-1)"
      @keydown.enter.prevent="results[index]?.run()"
    />
    <div class="list">
      <button
        v-for="(item, i) in results"
        :key="i"
        :id="'act-' + i"
        :class="{ selected: index === i }"
        @click="item.run()"
      >
        <span class="clip">{{ item.name }}</span><small class="clip">{{ item.hint }}</small
        ><ChevronRight />
      </button>
      <p v-if="!results.length">没有匹配结果</p>
    </div>
  </Modal>
</template>
<style scoped>
.list {
  max-height: 50vh;
  overflow: auto;
  margin-top: 12px;
}
.list button {
  width: 100%;
}
.list small {
  margin-left: auto;
}
.selected {
  background: var(--soft);
  color: var(--blue);
}
</style>
