<script setup lang="ts">
import { FileText, Folder, X } from 'lucide-vue-next'

export interface DeepSearchHit {
  path: string
  dir: string
  name: string
  isDir: boolean
}

export interface GrepSearchHit {
  path: string
  dir: string
  name: string
  line: number
  preview: string
}

defineProps<{
  deepHits: DeepSearchHit[] | null
  grepHits: GrepSearchHit[] | null
}>()

const emit = defineEmits<{
  openDeepHit: [hit: DeepSearchHit]
  openGrepHit: [hit: GrepSearchHit]
  clearDeep: []
  clearGrep: []
}>()
</script>

<template>
  <div v-if="deepHits !== null" class="deep-box">
    <div class="between deep-head">
      <span>递归搜索结果（{{ deepHits.length }} 项）</span>
      <button type="button" class="icon" title="关闭搜索结果" @click="emit('clearDeep')"><X :size="13" /></button>
    </div>
    <div v-if="!deepHits.length" class="search-empty">未在子目录中找到匹配项</div>
    <div v-else class="deep-list">
      <button
        v-for="hit in deepHits"
        :key="hit.path"
        type="button"
        class="deep-row"
        :title="hit.path"
        @click="emit('openDeepHit', hit)"
      >
        <Folder v-if="hit.isDir" :size="13" /><FileText v-else :size="13" />
        <span class="clip">{{ hit.name }}</span>
        <small class="clip">{{ hit.dir }}</small>
      </button>
    </div>
  </div>

  <div v-if="grepHits !== null" class="deep-box grep-box">
    <div class="between deep-head">
      <span>全文搜索命中 {{ grepHits.length }} 处</span>
      <button type="button" class="icon" title="关闭全文搜索结果" @click="emit('clearGrep')"><X :size="13" /></button>
    </div>
    <div v-if="!grepHits.length" class="search-empty">未在当前目录文本文件中找到匹配行</div>
    <div v-else class="deep-list">
      <button
        v-for="(hit, idx) in grepHits"
        :key="hit.path + ':' + hit.line + ':' + idx"
        type="button"
        class="grep-row"
        :title="hit.path + ':' + hit.line"
        @click="emit('openGrepHit', hit)"
      >
        <span class="between">
          <strong class="clip">{{ hit.name }}:{{ hit.line }}</strong>
          <small class="clip grep-dir">{{ hit.dir }}</small>
        </span>
        <code class="clip grep-preview">{{ hit.preview }}</code>
      </button>
    </div>
  </div>
</template>

<style scoped>
.deep-box {
  display: grid;
  gap: 4px;
  padding: 6px 8px;
  border-radius: 8px;
  border: 1px solid var(--line);
  background: var(--page);
  margin-bottom: 6px;
}
.deep-head {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--ink-soft);
}
.search-empty {
  font-size: 12px;
  color: var(--muted);
  padding: 4px 2px;
}
.deep-list {
  display: grid;
  gap: 2px;
  max-height: 180px;
  overflow: auto;
}
.deep-row {
  display: grid;
  grid-template-columns: 14px minmax(0, 1fr) minmax(0, 1fr);
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: 6px;
  text-align: left;
  font-size: 12px;
  color: var(--ink);
}
.deep-row:hover,
.grep-row:hover {
  background: var(--hover);
}
.deep-row small,
.grep-dir {
  color: var(--muted);
  text-align: right;
  font-size: 11px;
}
.grep-row {
  display: grid;
  gap: 2px;
  padding: 5px 6px;
  border-radius: 6px;
  text-align: left;
  font-size: 12px;
  color: var(--ink);
}
.grep-preview {
  font-family: var(--mono);
  font-size: 11px;
  color: var(--muted);
}
</style>
