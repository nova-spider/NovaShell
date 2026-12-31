<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { label, type Tab } from './model'
import Modal from './Modal.vue'

const props = defineProps<{ tabs: (Tab & { slot: string })[] }>()
defineEmits<{ close: []; select: [slot: string] }>()
type Sample = { cpu: number; memory: number; disk: number }
const hosts = computed(() => props.tabs.filter(t => t.native && t.state === 'ready'))
const samples = shallowRef<Record<string, Sample | string>>({})
const fields = ['cpu','memory','disk'] as const
let stopped = false
let timer = 0
async function refresh() {
  if (document.hidden) {
    if (!stopped) timer = window.setTimeout(refresh, 15000)
    return
  }
  const queue = hosts.value.slice()
  async function worker() {
    while (!stopped && queue.length) {
      const tab = queue.shift()!
      let result: Sample | string
      try { result = await invoke<Sample>('metrics', { id: tab.id }) }
      catch (e) { result = String(e) }
      if (!stopped) samples.value = { ...samples.value, [tab.id]: result }
    }
  }
  await Promise.all([worker(), worker(), worker()])
  if (!stopped) timer = window.setTimeout(refresh, 15000)
}
onMounted(refresh)
onBeforeUnmount(() => { stopped = true; window.clearTimeout(timer) })
</script>
<template>
  <Modal title="多机监控" class="fleet-monitor" @close="$emit('close')">
    <p>每轮结束 15 秒后刷新。点击会话切换终端。</p>
    <p v-if="!hosts.length">暂无可采集的 SSH 会话</p>
    <div class="sample"><strong>会话</strong><span>CPU</span><span>内存</span><span>磁盘</span></div>
    <button v-for="host in hosts" :key="host.id" class="sample" @click="$emit('select', host.slot)">
      <strong class="clip">{{ label(host) }}</strong>
      <template v-for="sample in [samples[host.id]]">
        <small v-if="!sample || typeof sample === 'string'" style="grid-column:span 3">{{ sample || '采集中…' }}</small>
        <template v-else>
          <span v-for="field in fields" :key="field" :class="{error: sample[field] >= 85}">{{ sample[field].toFixed(1) }}%</span>
        </template>
      </template>
    </button>
  </Modal>
</template>
<style scoped>
.sample { display:grid; grid-template-columns: 2fr repeat(3,1fr); width:100%; text-align:left; padding:12px; border-bottom:1px solid var(--line); font-variant-numeric:tabular-nums; }
</style>
