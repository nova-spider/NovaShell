<script setup lang="ts">
import { version } from '../package.json'
import { computed, nextTick, shallowRef, useTemplateRef, ref } from 'vue'
import {
  ArrowDownUp,
  Check,
  ChevronDown,
  ChevronRight,
  Columns2,
  Copy,
  Folder,
  FolderInput,
  FolderOpen,
  FolderPlus,
  KeyRound,
  MoreHorizontal,
  Pencil,
  Play,
  Plus,
  Search,
  Server,
  Settings2,
  Star,
  TerminalSquare,
  Trash2,
  Import,
  X,
} from 'lucide-vue-next'
import ContextMenu, { type MenuItem } from './ContextMenu.vue'
import { askConfirm } from './useConfirm'
import { hostColor, hostColorLabel, hostColors, key, endpoint, label, vaulted, type Host, type Tab } from './model'
const props = defineProps<{ hosts: Host[]; groupNames: string[]; tabs: Tab[]; current?: Tab }>()
const emit = defineEmits<{
  create: [group?: string]
  connect: [host: Host]
  connectSplit: [host: Host]
  settings: []
  keys: []
  batch: []
  edit: [host: Host]
  renameHost: [host: Host, name: string]
  clone: [host: Host]
  remove: [host: Host]
  star: [host: Host]
  transfer: []
  createGroup: [name: string]
  renameGroup: [oldName: string, newName: string]
  deleteGroup: [name: string]
  moveHost: [host: Host, group: string]
}>()
const query = shallowRef(''),
  onlyFav = shallowRef(false),
  colorFilter = shallowRef('')
const closed = ref(new Set<string>())
const filter = useTemplateRef<HTMLInputElement>('filter')
const menu = useTemplateRef<InstanceType<typeof ContextMenu>>('menu')
const groupInput = useTemplateRef<HTMLInputElement>('groupInput')
const maxVisible = shallowRef(100)
const groupDraft = shallowRef<{ mode: 'create' | 'rename'; target?: string; value: string }>()
const selectedKey = shallowRef('')
const renameDraft = shallowRef<{ host: Host; value: string }>()
const renameInput = useTemplateRef<HTMLInputElement[]>('renameInput')
const dragHost = shallowRef<Host>()
const dragOverGroup = shallowRef('')

async function startRenameHost(h: Host) {
  selectedKey.value = key(h)
  renameDraft.value = { host: h, value: h.name || label(h) }
  await nextTick()
  const el = renameInput.value?.[0]
  el?.focus()
  el?.select()
}
function commitRenameHost() {
  const d = renameDraft.value
  if (!d) return
  renameDraft.value = undefined
  const next = d.value.trim().slice(0, 64)
  if (next !== (d.host.name ?? '')) emit('renameHost', d.host, next)
}

function clearFilter() {
  query.value = ''
  onlyFav.value = false
  colorFilter.value = ''
}
async function openGroupEditor(mode: 'create' | 'rename', target?: string) {
  groupDraft.value = { mode, target, value: target ?? '' }
  await nextTick()
  groupInput.value?.focus()
  groupInput.value?.select()
}
function commitGroup() {
  const draft = groupDraft.value
  if (!draft) return
  const name = draft.value.trim()
  if (!name || name === '未分组') {
    groupDraft.value = undefined
    return
  }
  if (draft.mode === 'create') emit('createGroup', name)
  else if (draft.target && draft.target !== name) emit('renameGroup', draft.target, name)
  groupDraft.value = undefined
}

const usedColors = computed(() => {
  const seen = new Set<string>()
  for (const h of props.hosts) {
    const c = hostColor(h)
    if (c) seen.add(c)
  }
  const ordered = hostColors.map((p) => p.hex).filter((hex) => seen.delete(hex))
  return [...ordered, ...seen]
})
const activeColorFilter = computed(() =>
  colorFilter.value && usedColors.value.includes(colorFilter.value) ? colorFilter.value : '',
)
const colorChipTitle = (hex: string) =>
  hostColors.find((p) => p.hex === hex)?.label || hex.toUpperCase()

const groups = computed(() => {
  const map = new Map<string, Host[]>()
  const term = query.value.trim().toLowerCase()
  if (!term && !onlyFav.value && !activeColorFilter.value) {
    for (const g of props.groupNames) {
      map.set(g, [])
    }
  }
  for (const h of props.hosts) {
    if (onlyFav.value && !h.favorite) continue
    if (activeColorFilter.value && hostColor(h) !== activeColorFilter.value) continue
    if (term && ![h.name, h.group, h.note, endpoint(h)].join(' ').toLowerCase().includes(term)) continue
    const name = h.group || '未分组'
    if (!map.has(name)) map.set(name, [])
    map.get(name)!.push(h)
  }
  return [...map].map(([name, hosts]) => ({
    name,
    hosts: hosts.sort((a, b) => Number(b.favorite) - Number(a.favorite)),
  }))
})
const openKeys = computed(() => new Set(props.tabs.filter((t) => t.state === 'ready').map(key)))
function toggle(name: string) {
  if (closed.value.has(name)) closed.value.delete(name)
  else closed.value.add(name)
}
function openGroupMenu(event: MouseEvent, name: string) {
  const custom = name !== '未分组'
  const items: MenuItem[] = [
    {
      id: 'new-in-group',
      label: '在此分组新建连接',
      icon: Plus,
      action: () => emit('create', custom ? name : ''),
    },
    { id: 'sep-1', separator: true },
    {
      id: 'rename-group',
      label: '重命名分组',
      icon: Pencil,
      disabled: !custom,
      action: () => void openGroupEditor('rename', name),
    },
    {
      id: 'delete-group',
      label: '删除分组（主机移至未分组）',
      icon: Trash2,
      danger: true,
      disabled: !custom,
      action: async () => {
        if (
          await askConfirm({
            title: '删除服务器分组',
            message: `确定删除分组「${name}」？分组内的主机不会被删除，会自动移至「未分组」。`,
            confirmText: '删除分组',
            danger: true,
          })
        )
          emit('deleteGroup', name)
      },
    },
  ]
  void menu.value?.open(event.clientX, event.clientY, items, `分组 ${name} 操作`)
}
function openHostMenu(event: MouseEvent, h: Host) {
  const targets = [...props.groupNames, '未分组'].filter((g) => (g === '未分组' ? !!h.group : g !== h.group))
  const moveItems: MenuItem[] = targets.slice(0, 6).map((g) => ({
    id: 'move-' + g,
    label: `移动到「${g}」`,
    icon: FolderInput,
    action: () => emit('moveHost', h, g),
  }))
  const items: MenuItem[] = [
    { id: 'connect', label: '立即连接', icon: Play, action: () => emit('connect', h) },
    { id: 'split', label: '左右分屏打开', icon: Columns2, action: () => emit('connectSplit', h) },
    { id: 'sep-1', separator: true },
    { id: 'rename', label: '重命名', icon: Pencil, hint: 'F2', action: () => void startRenameHost(h) },
    { id: 'edit', label: '编辑主机', icon: Settings2, action: () => emit('edit', h) },
    { id: 'clone', label: '复制主机配置', icon: Copy, action: () => emit('clone', h) },
    {
      id: 'star',
      label: h.favorite ? '取消收藏' : '收藏主机',
      icon: Star,
      action: () => emit('star', h),
    },
    ...(moveItems.length ? [{ id: 'sep-move', separator: true }, ...moveItems] : []),
    { id: 'sep-2', separator: true },
    { id: 'remove', label: '移除主机', icon: Trash2, danger: true, action: () => emit('remove', h) },
  ]
  void menu.value?.open(event.clientX, event.clientY, items, `主机 ${label(h)} 操作`)
}
function onDragStart(h: Host, e: DragEvent) {
  dragHost.value = h
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('text/plain', key(h))
  }
}
function onDropGroup(name: string) {
  if (dragHost.value) emit('moveHost', dragHost.value, name)
  dragHost.value = undefined
  dragOverGroup.value = ''
}
defineExpose({
  focus() {
    filter.value?.focus()
    filter.value?.select()
  },
})
</script>
<template>
  <aside>
    <button class="primary create" @click="emit('create')" title="新建连接 · Ctrl Shift N">
      <Plus />新建连接
    </button>
    <div class="filter">
      <Search /><input
        ref="filter"
        v-model="query"
        type="search"
        aria-label="搜索主机"
        placeholder="搜索主机或分组"
      />
    </div>
    <div class="row caption">
      我的主机<small>{{ hosts.length }}</small>
      <div class="fill" />
      <button
        class="icon"
        title="新建服务器分组"
        aria-label="新建服务器分组"
        @click="openGroupEditor('create')"
      >
        <FolderPlus />
      </button>
      <button
        class="icon"
        :class="{ favorite: onlyFav }"
        :aria-pressed="onlyFav"
        title="仅显示收藏"
        aria-label="仅显示收藏"
        @click="onlyFav = !onlyFav"
      >
        <Star />
      </button>
    </div>
    <div v-if="usedColors.length" class="color-filters row" role="group" aria-label="按颜色筛选">
      <button
        type="button"
        class="color-all"
        :aria-pressed="!activeColorFilter"
        @click="colorFilter = ''"
      >
        全部
      </button>
      <button
        v-for="c in usedColors"
        :key="c"
        type="button"
        class="color-dot-btn"
        :aria-pressed="activeColorFilter === c"
        :title="`筛选 ${colorChipTitle(c)}`"
        :aria-label="`筛选 ${colorChipTitle(c)}`"
        @click="colorFilter = activeColorFilter === c ? '' : c"
      >
        <i class="chip-dot" :style="{ background: c }" />
      </button>
    </div>
    <form v-if="groupDraft" class="group-form row" @submit.prevent="commitGroup" @keydown.esc.stop="groupDraft = undefined">
      <input
        ref="groupInput"
        v-model="groupDraft.value"
        :placeholder="groupDraft.mode === 'create' ? '输入新分组名称' : '重命名分组'"
        aria-label="分组名称"
        maxlength="32"
        required
      />
      <button class="icon" title="保存分组"><Check /></button>
      <button type="button" class="icon" title="取消" @click="groupDraft = undefined"><X /></button>
    </form>
    <nav aria-label="主机列表">
      <div v-if="!groups.length" class="empty">
        <template v-if="hosts.length">
          没有匹配的主机<button @click="clearFilter">清除筛选</button>
        </template>
        <template v-else>
          <div class="folder"><FolderOpen /></div>
          <b>暂无保存的主机</b>
          <button @click="emit('transfer')"><Import />导入已有连接</button>
        </template>
      </div>
      <div v-for="g in groups" :key="g.name">
        <div
          class="group-row row"
          :class="{ dropover: dragOverGroup === g.name }"
          @contextmenu.prevent="openGroupMenu($event, g.name)"
          @dragover.prevent="dragHost && (dragOverGroup = g.name)"
          @dragleave="dragOverGroup === g.name && (dragOverGroup = '')"
          @drop.prevent="onDropGroup(g.name)"
        >
          <button class="group fill" :aria-expanded="!closed.has(g.name)" @click="toggle(g.name)">
            <ChevronRight v-if="closed.has(g.name)" /><ChevronDown v-else /><Folder /><span class="clip fill">{{
              g.name
            }}</span
            ><small>{{ g.hosts.length }}</small>
          </button>
          <button
            class="icon group-add"
            title="在此分组新建连接"
            :aria-label="'在 ' + g.name + ' 新建连接'"
            @click="emit('create', g.name === '未分组' ? '' : g.name)"
          >
            <Plus />
          </button>
        </div>
        <div v-if="!closed.has(g.name) || query">
          <div
            v-for="h in g.hosts.slice(0, maxVisible)"
            :key="key(h)"
            class="entry row"
            :class="{
              selected: selectedKey === key(h) || (!selectedKey && current && key(current) === key(h)),
              'has-color': !!hostColor(h),
            }"
            :style="hostColor(h) ? { '--host-color': hostColor(h) } : undefined"
            draggable="true"
            @dragstart="onDragStart(h, $event)"
            @dragend="dragHost = undefined; dragOverGroup = ''"
            @contextmenu.prevent="selectedKey = key(h); openHostMenu($event, h)"
          >
            <form
              v-if="renameDraft && key(renameDraft.host) === key(h)"
              class="rename-row row fill"
              @submit.prevent="commitRenameHost"
              @keydown.esc.stop="renameDraft = undefined"
            >
              <input
                ref="renameInput"
                v-model="renameDraft.value"
                class="rename-input fill"
                aria-label="重命名主机"
                maxlength="64"
                @blur="commitRenameHost"
              />
            </form>
            <template v-else>
              <button
                class="host fill"
                @click="selectedKey = key(h)"
                @dblclick="emit('connect', h)"
                @keydown.enter.prevent="emit('connect', h)"
                @keydown.f2.prevent="startRenameHost(h)"
                :title="[endpoint(h), h.note, hostColorLabel(h) ? `颜色标记：${hostColorLabel(h)}` : '', '双击连接 · F2 重命名 · 右键更多操作'].filter(Boolean).join('\n')"
              >
                <i v-if="openKeys.has(key(h))" title="已打开" /><KeyRound
                  v-else-if="vaulted(h)"
                  :style="hostColor(h) ? { color: hostColor(h) } : undefined"
                /><Server v-else :style="hostColor(h) ? { color: hostColor(h) } : undefined" />
                <span class="clip"
                  >{{ label(h) }}<small class="clip">{{ h.note || endpoint(h) }}</small></span
                >
              </button>
              <button
                class="icon"
                :class="{ favorite: h.favorite }"
                :title="h.favorite ? '取消收藏' : '收藏'"
                @click="emit('star', h)"
              >
                <Star />
              </button>
              <button class="icon" title="编辑或移除" @click="emit('edit', h)"><MoreHorizontal /></button>
            </template>
          </div>
          <div v-if="!g.hosts.length" class="group-empty">暂无主机，右键或拖入主机到此分组</div>
          <button v-if="g.hosts.length > maxVisible" class="more" @click="maxVisible += 100">
            显示更多 · 还有 {{ g.hosts.length - maxVisible }} 台
          </button>
        </div>
      </div>
    </nav>
    <div class="bottom">
      <button @click="emit('batch')"><TerminalSquare />批量巡检</button>
      <button @click="emit('keys')"><KeyRound />密钥管理</button>
      <button @click="emit('transfer')"><ArrowDownUp />导入与导出</button>
      <button @click="emit('settings')"><Settings2 />偏好设置<small>v{{ version.replace(/\.0-beta$/, ' Beta') }}</small></button>
    </div>
    <ContextMenu ref="menu" />
  </aside>
</template>
<style scoped>
aside {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--side);
  flex: none;
  border-right: 1px solid var(--line);
  padding: 12px 12px 0;
  min-height: 0;
}
.create {
  padding: 8px 10px;
  font-size: 13px;
}
.filter {
  position: relative;
  margin: 10px 0 10px;
}
.filter svg {
  position: absolute;
  top: 9px;
  left: 10px;
  color: var(--muted);
  width: 14px;
  height: 14px;
}
.filter input[type='search'] {
  padding: 6px 8px 6px 30px;
}
.caption {
  font-size: 13px;
  color: var(--sub);
  font-weight: 600;
  padding-left: 5px;
  gap: 4px;
}
.caption small {
  background: var(--hover);
  padding: 1px 6px;
  border-radius: 5px;
  font-size: 11px;
}
.bottom small {
  margin-left: auto;
}
.group-form {
  margin-top: 8px;
  gap: 4px;
}
.color-filters {
  margin-top: 6px;
  gap: 5px;
  flex-wrap: wrap;
  padding-left: 3px;
}
.color-all {
  padding: 2px 7px;
  font-size: 11px;
  border-radius: 99px;
  color: var(--muted);
}
.color-all[aria-pressed='true'] {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.color-dot-btn {
  width: 18px;
  height: 18px;
  padding: 0;
  border-radius: 50%;
  justify-content: center;
}
.color-dot-btn:hover {
  background: var(--hover);
}
.color-dot-btn[aria-pressed='true'] {
  box-shadow: 0 0 0 1.5px var(--side), 0 0 0 3px var(--accent);
}
.chip-dot {
  margin: 0 !important;
  width: 10px !important;
  height: 10px !important;
}
.group-form input {
  padding: 6px 8px;
  font-size: 12px;
}
.rename-row {
  padding: 3px 4px;
}
.rename-input {
  padding: 4px 7px !important;
  font-size: 12.5px;
}
nav {
  flex: 1;
  min-height: 0;
  overflow: auto;
  margin: 6px -7px 0;
}
.group,
.host,
.bottom button {
  width: 100%;
  text-align: left;
  justify-content: flex-start;
}
.group-row {
  gap: 2px;
  border-radius: 7px;
}
.group-row.dropover {
  background: var(--soft);
  outline: 1px dashed var(--accent);
}
.group {
  color: var(--sub);
  gap: 6px;
  padding: 7px 8px;
}
.group svg:first-child {
  width: 13px;
}
.group svg:nth-child(2) {
  color: var(--blue);
}
.group-add {
  width: 26px;
  height: 26px;
  opacity: 0;
}
.group-row:hover .group-add,
.group-row:focus-within .group-add {
  opacity: 1;
}
.group-add svg {
  width: 14px;
  height: 14px;
}
.group-empty {
  padding: 6px 14px 10px 26px;
  font-size: 11px;
  color: var(--muted);
}
.entry {
  position: relative;
  gap: 0;
  margin-top: 2px;
  border-radius: 8px;
}
.entry.has-color::before {
  content: '';
  position: absolute;
  left: 4px;
  top: 50%;
  transform: translateY(-50%);
  width: 3px;
  height: 18px;
  border-radius: 99px;
  background: var(--host-color);
  pointer-events: none;
}
.selected {
  background: var(--soft);
}
.host {
  padding: 9px 0 9px 14px;
}
.host small {
  display: block;
  font-size: 11px;
  margin-top: 3px;
}
.host svg,
.bottom svg {
  color: var(--muted);
}
.entry .icon {
  width: 26px;
}
.entry .icon svg,
.caption svg {
  width: 15px;
}
.more {
  width: 100%;
  font-size: 12px;
  color: var(--blue);
}
.favorite svg {
  color: #e7a634;
  fill: currentColor;
}
i {
  margin: 0 5px;
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--green);
  flex: none;
}
.empty {
  text-align: center;
  margin: 36px 0 0;
  display: grid;
  justify-items: center;
  gap: 8px;
  color: var(--muted);
  font-size: 12px;
}
.folder {
  width: 48px;
  height: 44px;
  display: grid;
  place-items: center;
  color: var(--muted);
}
.folder svg {
  width: 36px;
  height: 36px;
  stroke-width: 1.3;
}
.empty b {
  font-weight: 400;
}
.empty button {
  color: var(--blue);
  padding: 5px;
}
.bottom {
  border-top: 1px solid var(--line);
  padding: 11px 0 14px;
}
.bottom button {
  gap: 11px;
  padding: 10px;
  color: var(--sub);
}
</style>
