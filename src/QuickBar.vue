<script setup lang="ts">
import { computed, reactive, shallowRef } from 'vue'
import { CodeXml, Play, Plus, SendHorizontal, X } from 'lucide-vue-next'
import { extractTemplateVars, fillTemplateVars, type Snippet } from './model'

const props = defineProps<{ snippets: Snippet[]; ready: boolean }>()
const emit = defineEmits<{
  insert: [command: string, autoRun: boolean]
  manage: []
  close: []
}>()

const activeGroup = shallowRef('全部')
const pending = shallowRef<{ snippet: Snippet; vars: string[] }>()
const varValues = reactive<Record<string, string>>({})

const groups = computed(() => {
  const set = new Set<string>(['全部'])
  for (const s of props.snippets) set.add(s.group || '常用')
  return [...set]
})

const filtered = computed(() =>
  activeGroup.value === '全部'
    ? props.snippets
    : props.snippets.filter((s) => (s.group || '常用') === activeGroup.value),
)

function trigger(s: Snippet) {
  if (!props.ready) return
  const vars = extractTemplateVars(s.command)
  if (vars.length) {
    for (const k of Object.keys(varValues)) delete varValues[k]
    for (const v of vars) varValues[v] = ''
    pending.value = { snippet: s, vars }
    return
  }
  emit('insert', s.command, !!s.autoRun)
}

function submitVars() {
  if (!pending.value) return
  const finalCmd = fillTemplateVars(pending.value.snippet.command, varValues)
  const autoRun = !!pending.value.snippet.autoRun
  pending.value = undefined
  emit('insert', finalCmd, autoRun)
}
</script>

<template>
  <section class="quickbar" aria-label="快捷命令栏">
    <div class="qb-top row">
      <span class="qb-title row"><CodeXml :size="14" />快捷命令栏</span>
      <div class="qb-groups row">
        <button
          v-for="g in groups"
          :key="g"
          type="button"
          class="qb-tab"
          :aria-pressed="activeGroup === g"
          @click="activeGroup = g"
        >
          {{ g }}
        </button>
      </div>
      <div class="fill" />
      <button type="button" class="qb-act" title="管理快捷命令" @click="emit('manage')">
        <Plus :size="13" />管理
      </button>
      <button type="button" class="icon qb-close" title="收起快捷命令栏" @click="emit('close')">
        <X :size="13" />
      </button>
    </div>

    <form v-if="pending" class="qb-vars row" @submit.prevent="submitVars" @keydown.esc.stop="pending = undefined">
      <strong>{{ pending.snippet.name }}：</strong>
      <label v-for="v in pending.vars" :key="v" class="row var-field">
        <span>{{ v }}</span>
        <input v-model="varValues[v]" :placeholder="`输入 ${v}`" required autofocus />
      </label>
      <button class="primary qb-go">
        <Play v-if="pending.snippet.autoRun" :size="13" /><SendHorizontal v-else :size="13" />
        {{ pending.snippet.autoRun ? '执行' : '填入' }}
      </button>
      <button type="button" class="secondary qb-go" @click="pending = undefined">取消</button>
    </form>

    <div v-else class="qb-chips row">
      <button
        v-for="(s, idx) in filtered"
        :key="idx + '-' + s.name"
        type="button"
        class="qb-chip"
        :disabled="!ready"
        :title="`${s.command}（${s.autoRun ? '点击直接执行' : '点击填入终端，不自动回车'}）`"
        @click="trigger(s)"
      >
        <Play v-if="s.autoRun" :size="11" class="run-ico" />
        <span>{{ s.name }}</span>
      </button>
    </div>
  </section>
</template>

<style scoped>
.quickbar {
  background: var(--side);
  border-top: 1px solid var(--line);
  padding: 6px 10px;
  display: grid;
  gap: 6px;
  flex: none;
}
.qb-top {
  gap: 6px;
}
.qb-title {
  font-size: 11.5px;
  font-weight: 600;
  color: var(--sub);
  gap: 5px;
}
.qb-groups {
  gap: 3px;
  overflow-x: auto;
  scrollbar-width: none;
}
.qb-tab {
  padding: 2px 7px;
  font-size: 11px;
  color: var(--muted);
  border-radius: 5px;
}
.qb-tab[aria-pressed='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.qb-act {
  padding: 2px 7px;
  font-size: 11px;
  color: var(--blue);
}
.qb-close {
  width: 22px;
  height: 22px;
}
.qb-chips {
  gap: 5px;
  overflow-x: auto;
  padding-bottom: 1px;
  scrollbar-width: none;
}
.qb-chip {
  padding: 4px 9px;
  font-size: 12px;
  border-radius: 6px;
  background: var(--page);
  border: 1px solid var(--line);
  color: var(--ink);
  gap: 5px;
}
.qb-chip:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--blue);
}
.run-ico {
  color: var(--green);
}
.qb-vars {
  flex-wrap: wrap;
  gap: 8px;
  font-size: 12px;
}
.var-field {
  gap: 5px;
}
.var-field input {
  width: 140px;
  padding: 4px 8px;
  font-size: 12px;
}
.qb-go {
  padding: 4px 10px;
  font-size: 12px;
}
</style>
