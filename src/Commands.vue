<script setup lang="ts">
import { ref, shallowRef, computed } from 'vue'
import { Check, Copy, Pencil, Plus, SendHorizontal, Trash2 } from 'lucide-vue-next'
import { endpoint, label, type Snippet, type Tab } from './model'
import { askConfirm } from './useConfirm'
import Modal from './Modal.vue'
const items = defineModel<Snippet[]>({ required: true })
const props = defineProps<{ tabs: Tab[]; current?: Tab }>()
const emit = defineEmits<{ close: []; copy: [text: string]; send: [command: string, ids: string[]] }>()
const editing = shallowRef(-1),
  command = shallowRef(''),
  name = shallowRef(''),
  group = shallowRef('常用'),
  autoRun = shallowRef(false)
const ready = computed(() => props.tabs.filter((t) => t.state === 'ready'))
const targets = ref<string[]>(props.current?.state === 'ready' ? [props.current.id] : [])
const recipients = computed(() => ready.value.filter((t) => targets.value.includes(t.id)))
const selected = shallowRef(false)
function edit(index: number) {
  editing.value = index
  name.value = items.value[index]?.name ?? ''
  command.value = items.value[index]?.command ?? ''
  group.value = items.value[index]?.group ?? '常用'
  autoRun.value = !!items.value[index]?.autoRun
  selected.value = true
}
function save() {
  const list = [...items.value]
  if (!name.value || !command.value || /[\x00-\x1f\x7f]/.test(command.value)) return
  list[editing.value] = {
    name: name.value,
    command: command.value,
    group: group.value.trim() || '常用',
    autoRun: autoRun.value,
  }
  items.value = list
  selected.value = false
}
async function send(s: Snippet) {
  if (
    recipients.value.length > 1 &&
    !(await askConfirm({
      title: '批量填入快捷命令',
      message: `向以下 ${recipients.value.length} 个终端填入「${s.command}」？（仅填入，不自动发送回车）`,
      detail: recipients.value.map(endpoint).join('\n'),
      confirmText: '确认填入',
    }))
  )
    return
  emit(
    'send',
    s.command,
    recipients.value.map((t) => t.id),
  )
}
</script>
<template>
  <Modal title="快捷命令" @close="emit('close')">
    <form v-if="selected" class="stack" @submit.prevent="save">
      <div class="row">
        <label class="field fill">名称<input v-model.trim="name" maxlength="40" required autofocus /></label>
        <label class="field" style="width: 140px"
          >分组<input v-model.trim="group" maxlength="20" placeholder="常用"
        /></label>
      </div>
      <label class="field"
        >单行命令（支持 &#123;&#123;变量名&#125;&#125; 占位符）<input
          v-model.trim="command"
          maxlength="2048"
          spellcheck="false"
          required
      /></label>
      <label class="check"
        ><input type="checkbox" v-model="autoRun" />在底部快捷命令栏点击时直接回车执行（默认仅填入）</label
      >
      <p>命令以明文保存在本机，请勿填写密码或令牌。</p>
      <div class="actions">
        <button type="button" @click="selected = false">取消</button
        ><button class="primary" :disabled="!command || !name"><Check />保存</button>
      </div>
    </form>
    <template v-else>
      <p>
        {{ ready.length ? '仅填入选中的终端，不附加回车。全屏程序会跳过。' : '打开终端后可直接填入命令。' }}
      </p>
      <div class="targets" v-if="ready.length">
        <label v-for="(t, i) in ready" :key="t.id" class="check"
          ><input type="checkbox" v-model="targets" :value="t.id" />{{ i + 1 }} · {{ label(t) }}
          <small class="clip">{{ endpoint(t) }}</small></label
        >
      </div>
      <div class="list">
        <div v-for="(s, i) in items" :key="i" class="row snippet">
          <div class="fill">
            {{ s.name }}
            <small v-if="s.group" class="tag">{{ s.group }}</small>
            <small v-if="s.autoRun" class="tag run">直执</small>
            <code>{{ s.command }}</code>
          </div>
          <button
            v-if="ready.length"
            class="icon"
            :disabled="!recipients.length"
            title="填入选中终端"
            @click="send(s)"
          >
            <SendHorizontal />
          </button>
          <button class="icon" title="复制" @click="emit('copy', s.command)"><Copy /></button>
          <button class="icon" title="编辑" @click="edit(i)"><Pencil /></button>
          <button class="icon danger" title="移除" @click="items = items.filter((_, j) => j !== i)">
            <Trash2 />
          </button>
        </div>
      </div>
      <div class="actions">
        <button class="primary" @click="edit(items.length)"><Plus />添加命令</button>
      </div>
    </template>
  </Modal>
</template>
<style scoped>
.targets,
.list {
  overflow: auto;
  margin-top: 12px;
}
.targets {
  max-height: 14vh;
}
.targets label {
  padding: 5px;
}
.list {
  max-height: 42vh;
}
.snippet {
  padding: 10px 0;
  border-bottom: 1px solid var(--line);
  gap: 3px;
}
code {
  display: block;
  margin-top: 4px;
  font: 13px var(--mono);
  color: var(--blue);
  overflow-wrap: anywhere;
}
.tag {
  display: inline-block;
  margin-left: 6px;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--hover);
  font-size: 11px;
}
.tag.run {
  background: color-mix(in srgb, var(--green) 16%, transparent);
  color: var(--green);
}
</style>
