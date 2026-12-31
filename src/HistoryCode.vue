<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, shallowRef, useTemplateRef } from 'vue'
import { ChevronDown, ChevronUp } from 'lucide-vue-next'
import { alignDiff, changedSpan, computeLineDiff, type CompareLine } from './diff'

const props = defineProps<{ before: string; after?: string; dirty: boolean }>()
const diff = computed(() => props.after === undefined ? undefined : computeLineDiff(props.before, props.after))
const layout = computed(() => {
  if (diff.value) return alignDiff(diff.value.rows)
  const lines: CompareLine[] = props.before.replace(/\r\n/g, '\n').split('\n')
    .map((text, i) => ({ left: { kind: 'same', text, leftLine: i + 1 } }))
  return { lines, changes: [] as number[] }
})
const sides = computed(() => diff.value ? ['left', 'right'] as const : ['left'] as const)
const panes = useTemplateRef<HTMLDivElement[]>('panes')
const lineHeight = 22
const top = shallowRef(0)
const height = shallowRef(600)
const change = shallowRef(0)
const changes = computed(() => layout.value.changes)
const virtual = computed(() => layout.value.lines.length > 1000)
const start = computed(() => virtual.value ? Math.max(0, Math.floor(top.value / lineHeight) - 14) : 0)
const visible = computed(() => {
  const stop = virtual.value ? start.value + Math.ceil(height.value / lineHeight) + 30 : undefined
  return layout.value.lines.slice(start.value, stop).map((line, i) => {
    const span = line.left && line.right && line.left !== line.right
      ? changedSpan(line.left.text, line.right.text) : undefined
    return { line, span, index: start.value + i }
  })
})

function sync(event: Event) {
  const source = event.currentTarget as HTMLElement
  if (source.scrollTop === top.value) return
  top.value = source.scrollTop
  for (const pane of panes.value ?? []) {
    if (pane !== source) pane.scrollTop = top.value
  }
}
function jump(delta: number) {
  const count = changes.value.length
  if (!count) return
  change.value = (change.value + delta + count) % count
  const target = Math.max(0, changes.value[change.value] * lineHeight - height.value / 3)
  for (const pane of panes.value ?? []) pane.scrollTop = target
  top.value = panes.value?.[0]?.scrollTop ?? 0
}
const observer = new ResizeObserver(([entry]) => { height.value = entry.contentRect.height })
onMounted(async () => {
  const first = panes.value?.[0]
  if (!first) return
  height.value = first.clientHeight
  observer.observe(first)
  await nextTick()
  jump(0)
})
onBeforeUnmount(() => observer.disconnect())
</script>

<template>
  <div class="summary row">
    <template v-if="diff">
      <span class="plus">+{{ diff.added }} 新增</span>
      <span class="minus">−{{ diff.removed }} 删除</span>
      <span v-if="diff.truncated">大文件近似对齐</span>
      <span v-if="!changes.length">没有行内容差异</span>
      <div v-else class="row navigation">
        <span aria-live="polite">{{ change + 1 }} / {{ changes.length }} 处</span>
        <button class="icon" title="上一处修改" aria-label="上一处修改" @click="jump(-1)"><ChevronUp /></button>
        <button class="icon" title="下一处修改" aria-label="下一处修改" @click="jump(1)"><ChevronDown /></button>
      </div>
    </template>
    <template v-else>{{ before ? layout.lines.length + ' 行' : '空文件' }}</template>
  </div>
  <div class="code-view" :class="{ changes: diff }" :style="{ '--line-height': lineHeight + 'px', '--digits': Math.max(3, String(layout.lines.length).length) + 'ch' }">
    <div v-for="side in sides" :key="side" class="column">
      <div v-if="diff" class="caption">{{ side === 'left' ? '修改前 · 历史版本' : dirty ? '修改后 · 当前草稿' : '修改后 · 当前文件' }}</div>
      <div ref="panes" class="source" tabindex="0" :aria-label="side === 'left' ? '历史内容' : '当前内容'" @scroll="sync">
        <div class="sheet" :style="{ height: layout.lines.length * lineHeight + 'px', paddingTop: start * lineHeight + 'px' }">
          <div v-for="{ line, span, index } in visible" :key="index" class="code-line"
            :class="[line[side]?.kind ?? 'gap-line', { focus: index === changes[change] }]">
            <span class="number" aria-hidden="true">{{ side === 'left' ? line.left?.leftLine : line.right?.rightLine }}<b v-if="diff">{{ line[side]?.kind === 'add' ? '+' : line[side]?.kind === 'del' ? '−' : '' }}</b></span>
            <span v-if="span && line[side]">{{ line[side].text.slice(0, span.start) }}<mark>{{ line[side].text.slice(span.start, line[side].text.length - span.end) }}</mark>{{ line[side].text.slice(line[side].text.length - span.end) }}</span>
            <span v-else>{{ line[side]?.text }}</span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.summary { min-height: 26px; gap: 12px; font-size: 12px; color: var(--muted); }
.plus, .add .number { color: var(--green); }
.minus, .del .number { color: var(--danger); }
.navigation { margin-left: auto; gap: 4px; }
.navigation button { width: 26px; height: 26px; }
.code-view { display: flex; flex: 1; min-height: 0; border-radius: 9px; overflow: hidden; border: 1px solid var(--line); }
.column { flex: 1; min-width: 0; display: flex; flex-direction: column; }
.column + .column { border-left: 1px solid var(--line); }
.caption { padding: 8px 12px; border-bottom: 1px solid var(--line); background: var(--page); font-size: 12px; font-weight: 600; }
.source { flex: 1; overflow: auto; overscroll-behavior: contain; font: 13px/var(--line-height) var(--mono); user-select: text; tab-size: 4; }
.changes .source { overflow-x: scroll; }
.sheet { width: max-content; min-width: 100%; box-sizing: border-box; }
.code-line { display: flex; height: var(--line-height); white-space: pre; padding-right: 14px; }
.code-line:hover { box-shadow: inset 0 0 0 1px var(--line); }
.number { position: sticky; left: 0; flex: none; text-align: right; user-select: none; background: var(--page); color: var(--muted); min-width: calc(var(--digits) + 18px); padding: 0 9px; margin-right: 10px; border-right: 1px solid var(--line); }
.number b { display: inline-block; width: 14px; }
.focus .number { box-shadow: inset 3px 0 var(--blue); }
.add { --tint: var(--green); }
.del { --tint: var(--danger); }
.add, .del { background: color-mix(in srgb, var(--tint) 11%, transparent); }
mark { background: color-mix(in srgb, var(--tint) 25%, transparent); color: inherit; border-radius: 2px; }
.gap-line { background: repeating-linear-gradient(135deg, var(--page) 0 4px, var(--line) 4px 5px); }
</style>
