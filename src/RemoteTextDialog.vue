<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Code2,
  Copy,
  ExternalLink,
  FileText,
  RefreshCw,
  Replace,
  Save,
  Search,
  Sparkles,
  WrapText,
  X,
} from 'lucide-vue-next'
import Modal from './Modal.vue'
import FileHistory from './FileHistory.vue'
import { askConfirm } from './useConfirm'
import {
  computeFoldRegions,
  detectLanguage,
  syntaxLanguages,
  tokenizeLine,
  type SyntaxLanguage,
} from './codeSyntax'
import {
  buildConflictDiff,
  formatJsonText,
  validateConfigText,
  type ConflictDiffLine,
} from './configCheck'
import type { RemoteText } from './model'

const { file, connected } = defineProps<{ file: RemoteText; connected: boolean }>()
const emit = defineEmits<{ close: []; saved: [result: RemoteText]; notify: [text: string] }>()
const loading = shallowRef(!!file.name)
const failed = shallowRef(false),
  error = shallowRef(''),
  status = shallowRef(''),
  busy = shallowRef(false),
  copied = shallowRef(false),
  wrap = shallowRef(false),
  showFind = shallowRef(false),
  findText = shallowRef(''),
  replaceText = shallowRef(''),
  matchCase = shallowRef(false),
  useRegex = shallowRef(false),
  wholeWord = shallowRef(false),
  activeMatch = shallowRef(0),
  gotoLineInput = shallowRef(''),
  showGoto = shallowRef(false)
let copyTimer = 0
const content = shallowRef(''),
  original = shallowRef(''),
  name = shallowRef('')
const editorRef = useTemplateRef<HTMLTextAreaElement>('editorRef')
const highlightRef = useTemplateRef<HTMLDivElement>('highlightRef')
const gutterRef = useTemplateRef<HTMLDivElement>('gutterRef')
const foldRef = useTemplateRef<HTMLDivElement>('foldRef')
const findInputRef = useTemplateRef<HTMLInputElement>('findInputRef')
const gotoInputRef = useTemplateRef<HTMLInputElement>('gotoInputRef')

const LINE_HEIGHT = 22
const FOLD_ROW_HEIGHT = 21
const OVERSCAN = 24
const scrollTop = shallowRef(0)
const viewportHeight = shallowRef(480)
const foldScrollTop = shallowRef(0)

const backup = shallowRef('')
const viewMode = shallowRef<'edit' | 'fold'>('edit')
const syntaxEnabled = shallowRef(true)
const language = shallowRef<SyntaxLanguage>(detectLanguage(file.name))
const foldedStarts = ref<number[]>([])
const showHistory = shallowRef(false)
const conflictRemote = shallowRef<string | null>(null)
const conflictDiff = computed<ConflictDiffLine[]>(() =>
  conflictRemote.value === null ? [] : buildConflictDiff(conflictRemote.value, output.value),
)
const canValidate = computed(() => ['json', 'yaml', 'conf'].includes(language.value))

function runValidate() {
  const res = validateConfigText(content.value, language.value)
  if (res.ok) {
    error.value = ''
    status.value = res.message
  } else {
    status.value = ''
    error.value = res.message
    if (res.line) jumpToLine(res.line)
  }
}

function runFormatJson() {
  if (language.value !== 'json') return
  try {
    content.value = formatJsonText(content.value)
    error.value = ''
    status.value = '已完成 JSON 格式化'
  } catch (e) {
    const res = validateConfigText(content.value, 'json')
    error.value = res.message || String(e)
    if (res.line) jumpToLine(res.line)
  }
}

function applyHistory(text: string) {
  showHistory.value = false
  viewMode.value = 'edit'
  content.value = text
  status.value = '已恢复到草稿，按 Ctrl+S 保存到远端'
  void nextTick(() => editorRef.value?.focus())
}

const lines = computed(() => content.value.split('\n'))
const lineCount = computed(() => Math.max(1, lines.value.length))
const canHighlightLive = computed(
  () => syntaxEnabled.value && language.value !== 'plain' && !wrap.value,
)
const editWindow = computed(() => {
  const total = lineCount.value
  const start = Math.max(0, Math.floor(scrollTop.value / LINE_HEIGHT) - OVERSCAN)
  const visible = Math.ceil(viewportHeight.value / LINE_HEIGHT)
  const end = Math.min(total, start + visible + OVERSCAN * 2)
  return { start, end, topPad: start * LINE_HEIGHT, totalHeight: total * LINE_HEIGHT }
})
const visibleLineNumbers = computed(() => {
  const { start, end } = editWindow.value
  const out: number[] = []
  for (let i = start; i < end; i++) out.push(i + 1)
  return out
})
const tokenizedWindow = computed(() => {
  if (!canHighlightLive.value) return []
  const lang = language.value
  const { start, end } = editWindow.value
  const all = lines.value
  const out: { lineIndex: number; tokens: ReturnType<typeof tokenizeLine> }[] = []
  for (let i = start; i < end; i++) {
    out.push({ lineIndex: i, tokens: tokenizeLine(all[i] ?? '', lang) })
  }
  return out
})

const foldRegions = computed(() => computeFoldRegions(lines.value, language.value))
const foldedSet = computed(() => new Set(foldedStarts.value))

watch(content, () => {
  if (foldedStarts.value.length) {
    const valid = foldRegions.value
    foldedStarts.value = foldedStarts.value.filter((start) => valid.has(start))
  }
})

const visibleFoldRows = computed(() => {
  const all = lines.value
  const regions = foldRegions.value
  const folded = foldedSet.value
  const rows: { lineIndex: number; foldEnd?: number; isFolded: boolean; hiddenCount: number }[] = []
  let i = 0
  while (i < all.length) {
    const foldEnd = regions.get(i)
    const isFolded = foldEnd !== undefined && folded.has(i)
    rows.push({
      lineIndex: i,
      foldEnd,
      isFolded,
      hiddenCount: isFolded && foldEnd !== undefined ? foldEnd - i : 0,
    })
    if (isFolded && foldEnd !== undefined) {
      i = foldEnd + 1
    } else {
      i++
    }
  }
  return rows
})

const foldWindow = computed(() => {
  const rows = visibleFoldRows.value
  const lang = language.value
  const all = lines.value
  const start = Math.max(0, Math.floor(foldScrollTop.value / FOLD_ROW_HEIGHT) - OVERSCAN)
  const visible = Math.ceil(viewportHeight.value / FOLD_ROW_HEIGHT)
  const end = Math.min(rows.length, start + visible + OVERSCAN * 2)
  const slice = rows.slice(start, end).map((row) => ({
    ...row,
    tokens: tokenizeLine(all[row.lineIndex] ?? '', lang),
  }))
  return {
    rows: slice,
    topPad: start * FOLD_ROW_HEIGHT,
    totalHeight: rows.length * FOLD_ROW_HEIGHT,
  }
})

function onFoldScroll() {
  if (!foldRef.value) return
  foldScrollTop.value = foldRef.value.scrollTop
  if (foldRef.value.clientHeight) viewportHeight.value = foldRef.value.clientHeight
}

function toggleFold(startLine: number) {
  const idx = foldedStarts.value.indexOf(startLine)
  if (idx >= 0) foldedStarts.value.splice(idx, 1)
  else foldedStarts.value.push(startLine)
}
function foldAll() {
  foldedStarts.value = [...foldRegions.value.keys()]
}
function unfoldAll() {
  foldedStarts.value = []
}

const dirty = computed(() => content.value !== original.value)
const output = computed(() =>
  original.value.includes('\r\n') && dirty.value ? content.value.replace(/\r?\n/g, '\r\n') : content.value,
)
const bytes = computed(() => new TextEncoder().encode(output.value).length)

function buildSearchRegex(): RegExp | null {
  if (!findText.value) return null
  try {
    let pattern = useRegex.value ? findText.value : findText.value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
    if (wholeWord.value) pattern = `\\b(?:${pattern})\\b`
    return new RegExp(pattern, matchCase.value ? 'g' : 'gi')
  } catch {
    return null
  }
}

const matches = computed(() => {
  const re = buildSearchRegex()
  if (!re) return [] as { start: number; end: number }[]
  const text = content.value
  const out: { start: number; end: number }[] = []
  let m: RegExpExecArray | null
  let guard = 0
  while ((m = re.exec(text)) !== null && guard < 10_000) {
    guard++
    if (!m[0].length) {
      re.lastIndex++
      continue
    }
    out.push({ start: m.index, end: m.index + m[0].length })
  }
  return out
})

const invalidName = computed(
  () => !name.value || name.value === '.' || name.value === '..' || name.value.includes('/'),
)

function syncScroll() {
  const el = editorRef.value
  if (!el) return
  scrollTop.value = el.scrollTop
  if (el.clientHeight) viewportHeight.value = el.clientHeight
  if (gutterRef.value) gutterRef.value.scrollTop = el.scrollTop
  if (highlightRef.value) {
    highlightRef.value.scrollTop = el.scrollTop
    highlightRef.value.scrollLeft = el.scrollLeft
  }
}

function jumpToOffset(start: number, end: number) {
  viewMode.value = 'edit'
  void nextTick(() => {
    const el = editorRef.value
    if (!el) return
    el.focus()
    el.setSelectionRange(start, end)
    const before = content.value.slice(0, start)
    const lineIdx = before.split('\n').length - 1
    const lineH = LINE_HEIGHT
    el.scrollTop = Math.max(0, lineIdx * lineH - el.clientHeight * 0.35)
    syncScroll()
  })
}

function jumpToLine(lineNo: number) {
  const target = Math.max(1, Math.min(lineCount.value, Math.floor(lineNo)))
  let offset = 0
  for (let i = 0; i < target - 1; i++) {
    offset += lines.value[i].length + 1
  }
  const end = offset + (lines.value[target - 1]?.length ?? 0)
  jumpToOffset(offset, end)
  showGoto.value = false
  status.value = `已定位至第 ${target} 行`
}

function findStep(delta: 1 | -1) {
  const list = matches.value
  if (!list.length) {
    status.value = useRegex.value && !buildSearchRegex() ? '正则表达式无效' : '未找到匹配内容'
    return
  }
  const el = editorRef.value
  const cursor = el ? (delta === 1 ? el.selectionEnd : el.selectionStart) : 0
  let idx =
    delta === 1
      ? list.findIndex((m) => m.start >= cursor)
      : (() => {
          for (let i = list.length - 1; i >= 0; i--) {
            if (list[i].end <= cursor) return i
          }
          return -1
        })()
  if (idx < 0) idx = delta === 1 ? 0 : list.length - 1
  activeMatch.value = idx + 1
  status.value = ''
  jumpToOffset(list[idx].start, list[idx].end)
}

function replaceOne() {
  const el = editorRef.value
  if (!el || !findText.value) return
  const re = buildSearchRegex()
  if (!re) {
    status.value = '正则表达式无效'
    return
  }
  const sel = content.value.slice(el.selectionStart, el.selectionEnd)
  re.lastIndex = 0
  const m = re.exec(sel)
  if (m && m.index === 0 && m[0].length === sel.length) {
    const start = el.selectionStart
    const nextVal = useRegex.value ? sel.replace(re, replaceText.value) : replaceText.value
    content.value = content.value.slice(0, start) + nextVal + content.value.slice(el.selectionEnd)
    void nextTick(() => {
      el.focus()
      el.setSelectionRange(start + nextVal.length, start + nextVal.length)
      findStep(1)
    })
  } else {
    findStep(1)
  }
}

function replaceAll() {
  const re = buildSearchRegex()
  if (!re) {
    if (findText.value) status.value = '正则表达式无效'
    return
  }
  const count = matches.value.length
  if (!count) return
  content.value = useRegex.value
    ? content.value.replace(re, replaceText.value)
    : content.value.replace(re, () => replaceText.value)
  status.value = `已替换 ${count} 处`
}

async function openExternal() {
  if (!file.name || !connected) return
  try {
    await invoke<string>('sftp_edit_external', { ...file })
    emit('notify', `已调用本机编辑器打开 ${file.name}（保存自动回传）`)
    emit('close')
  } catch (e) {
    error.value = String(e)
  }
}

onMounted(async () => {
  if (!file.name) return
  try {
    original.value = await invoke<string>('sftp_read_text', { ...file })
    content.value = original.value
    if (file.line && file.line > 1) {
      jumpToLine(file.line)
    }
  } catch (e) {
    failed.value = true
    error.value = String(e)
  } finally {
    loading.value = false
  }
})
onBeforeUnmount(() => window.clearTimeout(copyTimer))

async function close() {
  if (busy.value) return
  if (
    dirty.value &&
    !(await askConfirm({
      title: '放弃未保存的修改',
      message: '当前远程文件有尚未保存的修改，关闭后这些内容将丢失。',
      confirmText: '放弃修改',
      danger: true,
    }))
  )
    return
  emit('close')
}
async function copyAll() {
  try {
    await navigator.clipboard.writeText(output.value)
    copied.value = true
    error.value = ''
    window.clearTimeout(copyTimer)
    copyTimer = window.setTimeout(() => (copied.value = false), 2000)
  } catch {
    error.value = '无法访问剪贴板，请手动全选复制。'
  }
}
async function saveOverwrite(forceRemoteBase?: string) {
  if (!dirty.value || !connected || !file.name || busy.value || failed.value || loading.value || bytes.value > 1048576) return
  error.value = ''
  status.value = ''
  busy.value = true
  try {
    const expectedBase = forceRemoteBase ?? original.value
    backup.value = await invoke<string>('sftp_save_text', {
      ...file,
      data: output.value,
      overwrite: true,
      original: expectedBase,
    })
    original.value = output.value
    content.value = output.value
    conflictRemote.value = null
    status.value = forceRemoteBase ? '已强制覆盖并备份远端旧版' : '已保存修改'
    emit('saved', { ...file })
  } catch (e) {
    const msg = String(e)
    error.value = msg
    // Detect remote modification conflict and fetch latest remote version for visual diff
    if (/已变化|变更|修改|不一致|changed/i.test(msg)) {
      try {
        conflictRemote.value = await invoke<string>('sftp_read_text', { ...file })
      } catch {
        conflictRemote.value = null
      }
    }
  } finally {
    busy.value = false
  }
}

function adoptRemoteVersion() {
  if (conflictRemote.value === null) return
  original.value = conflictRemote.value
  content.value = conflictRemote.value
  conflictRemote.value = null
  error.value = ''
  status.value = '已重载远端最新版本'
}

function forceOverwriteRemote() {
  if (conflictRemote.value === null) return
  void saveOverwrite(conflictRemote.value)
}
async function restoreBackup() {
  if (!backup.value || busy.value || dirty.value) return
  busy.value = true
  try {
    content.value = await invoke<string>('sftp_read_text', { ...file, name: backup.value })
    status.value = '已载入上一版，确认后按 Ctrl+S 恢复'
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
async function saveAs() {
  if (!connected || busy.value || failed.value || loading.value) return
  if (invalidName.value) {
    error.value = '请输入单个文件名，不能使用 .、.. 或包含 / 的路径。'
    return
  }
  error.value = ''
  status.value = ''
  busy.value = true
  const target = { ...file, name: name.value }
  try {
    await invoke('sftp_save_text', { ...target, data: output.value, overwrite: false })
    emit('saved', target)
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
function onEditorKeydown(e: KeyboardEvent) {
  if (e.key === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey && e.target === editorRef.value) {
    e.preventDefault()
    const el = editorRef.value
    if (!el || busy.value) return
    const start = el.selectionStart
    const end = el.selectionEnd
    const indent = '  '
    content.value = content.value.slice(0, start) + indent + content.value.slice(end)
    void nextTick(() => {
      el.setSelectionRange(start + indent.length, start + indent.length)
    })
    return
  }
  if (e.ctrlKey && e.code === 'KeyS') {
    e.preventDefault()
    if (file.name) void saveOverwrite()
    else if (!invalidName.value) void saveAs()
  } else if (e.ctrlKey && e.code === 'KeyF') {
    e.preventDefault()
    showFind.value = true
    void nextTick(() => findInputRef.value?.focus())
  } else if (e.ctrlKey && e.code === 'KeyG') {
    e.preventDefault()
    showGoto.value = !showGoto.value
    if (showGoto.value) void nextTick(() => gotoInputRef.value?.focus())
  }
}
</script>
<template>
  <Modal
    :title="(file.name ? '在线编辑远程文件' : '新建远程文本文件') + (dirty ? ' · 未保存' : '')"
    class="text-editor"
    :busy="busy"
    @close="close"
  >
    <template #icon><FileText class="hero-icon" /></template>
    <div class="between editor-head">
      <code class="path fill">{{ file.path === '/' ? '/' : file.path + '/' }}{{ file.name }}</code>
      <div class="row toolbar-btns">
        <select v-model="language" class="lang-select" aria-label="语法高亮语言" title="切换语法高亮语言">
          <option v-for="l in syntaxLanguages" :key="l.id" :value="l.id">{{ l.label }}</option>
        </select>
        <button
          v-if="canValidate"
          type="button"
          class="secondary mini-btn"
          title="校验 JSON / YAML / TOML / Nginx 配置语法"
          @click="runValidate"
        >
          <CheckCircle2 :size="14" />校验
        </button>
        <button
          v-if="language === 'json'"
          type="button"
          class="secondary mini-btn"
          title="一键格式化 JSON（2 空格缩进）"
          @click="runFormatJson"
        >
          <Sparkles :size="14" />格式化
        </button>
        <button
          type="button"
          class="secondary mini-btn"
          :aria-pressed="viewMode === 'fold'"
          :title="foldRegions.size ? `代码折叠视图（检测到 ${foldRegions.size} 个可折叠块）` : '当前文件暂无可折叠代码块'"
          @click="viewMode = viewMode === 'fold' ? 'edit' : 'fold'"
        >
          <Code2 :size="14" />{{ viewMode === 'fold' ? '返回编辑' : `折叠视图 (${foldRegions.size})` }}
        </button>
        <button
          v-if="viewMode === 'fold' && foldRegions.size"
          type="button"
          class="secondary mini-btn"
          title="折叠全部代码块"
          @click="foldAll"
        >
          <ChevronsDownUp :size="13" />全折
        </button>
        <button
          v-if="viewMode === 'fold' && foldedStarts.length"
          type="button"
          class="secondary mini-btn"
          title="展开全部代码块"
          @click="unfoldAll"
        >
          <ChevronsUpDown :size="13" />展开
        </button>
        <button
          v-if="file.name"
          type="button"
          class="secondary mini-btn"
          :disabled="busy || loading || failed || !connected"
          @click="showHistory = true"
        >
          历史版本
        </button>
        <button
          type="button"
          class="secondary mini-btn"
          :aria-pressed="showFind"
          title="查找与替换（支持正则/大小写/整词）· Ctrl+F"
          @click="showFind = !showFind"
        >
          <Search :size="14" />查找
        </button>
        <button
          type="button"
          class="secondary mini-btn"
          :aria-pressed="wrap"
          title="切换自动换行"
          @click="wrap = !wrap"
        >
          <WrapText :size="14" />换行
        </button>
        <button
          v-if="file.name && connected"
          type="button"
          class="secondary mini-btn"
          title="调用本机 VS Code / 记事本打开，保存后自动回传"
          @click="openExternal"
        >
          <ExternalLink :size="14" />本机编辑
        </button>
      </div>
    </div>

    <div v-if="conflictRemote !== null" class="conflict-box">
      <div class="between conflict-head">
        <span class="row conflict-title">
          <AlertTriangle :size="15" />检测到远端文件已被他人修改，已拦截保存以防覆盖
        </span>
        <div class="row">
          <button type="button" class="secondary mini-btn" :disabled="busy" @click="adoptRemoteVersion">
            <RefreshCw :size="13" />放弃本地并载入远端
          </button>
          <button type="button" class="danger mini-btn" :disabled="busy" @click="forceOverwriteRemote">
            <Save :size="13" />备份远端并强制覆盖
          </button>
          <button type="button" class="icon" title="关闭冲突对比" @click="conflictRemote = null">
            <X :size="14" />
          </button>
        </div>
      </div>
      <div class="conflict-diff">
        <div v-if="!conflictDiff.length" class="muted" style="padding: 6px 8px">差异仅在换行符或尾部空白</div>
        <div v-for="(d, idx) in conflictDiff" :key="idx" class="diff-row" :class="d.kind">
          <span class="diff-sign">{{ d.kind === 'remote' ? '远端 -' : '本地 +' }}</span>
          <span class="diff-ln">{{ d.kind === 'remote' ? d.remoteLine : d.localLine }}</span>
          <code>{{ d.text || ' ' }}</code>
        </div>
      </div>
    </div>

    <div v-if="showFind && !loading && !failed" class="find-bar row">
      <input
        ref="findInputRef"
        v-model="findText"
        placeholder="查找内容（支持正则）"
        aria-label="查找内容"
        @keydown.enter.exact.prevent="findStep(1)"
        @keydown.shift.enter.prevent="findStep(-1)"
      />
      <button
        type="button"
        class="secondary flag-btn"
        :aria-pressed="matchCase"
        title="区分大小写"
        @click="matchCase = !matchCase"
      >
        Aa
      </button>
      <button
        type="button"
        class="secondary flag-btn"
        :aria-pressed="wholeWord"
        title="全词匹配"
        @click="wholeWord = !wholeWord"
      >
        W
      </button>
      <button
        type="button"
        class="secondary flag-btn"
        :aria-pressed="useRegex"
        title="正则表达式"
        @click="useRegex = !useRegex"
      >
        .*
      </button>
      <input v-model="replaceText" placeholder="替换为" aria-label="替换为" @keydown.enter.prevent="replaceOne" />
      <small v-if="findText" class="match-num">{{ activeMatch ? `${activeMatch}/` : '' }}{{ matches.length }}</small>
      <button type="button" class="icon" title="上一个 (Shift+Enter)" @click="findStep(-1)"><ArrowUp :size="14" /></button>
      <button type="button" class="icon" title="下一个 (Enter)" @click="findStep(1)"><ArrowDown :size="14" /></button>
      <button type="button" class="secondary mini-btn" @click="replaceOne"><Replace :size="13" />替换</button>
      <button type="button" class="secondary mini-btn" @click="replaceAll">全部</button>
      <button type="button" class="icon" title="关闭查找" @click="showFind = false"><X /></button>
    </div>

    <form v-if="showGoto && !loading && !failed" class="find-bar row" @submit.prevent="jumpToLine(Number(gotoLineInput))">
      <input
        ref="gotoInputRef"
        v-model="gotoLineInput"
        type="number"
        min="1"
        :max="lineCount"
        :placeholder="`跳转到行号 (1 - ${lineCount})`"
      />
      <button class="secondary mini-btn">跳转</button>
      <button type="button" class="icon" @click="showGoto = false"><X /></button>
    </form>

    <p v-if="loading">正在读取远端文件…</p>
    <form v-else-if="!failed" @submit.prevent="saveAs" @keydown="onEditorKeydown">
      <!-- Virtualized Code Folding & Syntax Inspection View -->
      <div v-if="viewMode === 'fold'" ref="foldRef" class="editor-shell fold-view" @scroll="onFoldScroll">
        <div :style="{ height: foldWindow.totalHeight + 'px', paddingTop: foldWindow.topPad + 'px', boxSizing: 'border-box' }">
          <div
            v-for="row in foldWindow.rows"
            :key="row.lineIndex"
            class="fold-line"
            @dblclick="jumpToLine(row.lineIndex + 1)"
          >
            <span class="fold-ln">{{ row.lineIndex + 1 }}</span>
            <button
              v-if="row.foldEnd !== undefined"
              type="button"
              class="fold-toggle"
              :title="row.isFolded ? '展开代码块' : '折叠代码块'"
              @click="toggleFold(row.lineIndex)"
            >
              <ChevronRight v-if="row.isFolded" :size="12" /><ChevronDown v-else :size="12" />
            </button>
            <span v-else class="fold-spacer" />
            <code class="fold-code"
              ><span
                v-for="(tok, ti) in row.tokens"
                :key="ti"
                :class="tok.kind"
                >{{ tok.text }}</span
              ><button
                v-if="row.isFolded"
                type="button"
                class="fold-pill"
                @click="toggleFold(row.lineIndex)"
              >
                … 折叠 {{ row.hiddenCount }} 行
              </button></code
            >
          </div>
        </div>
      </div>

      <!-- Virtualized Live Syntax-Highlighted Editor -->
      <div v-show="viewMode === 'edit'" class="editor-shell">
        <div v-if="!wrap" ref="gutterRef" class="gutter" aria-hidden="true">
          <div
            class="gutter-inner"
            :style="{ height: editWindow.totalHeight + 'px', paddingTop: editWindow.topPad + 'px' }"
          >
            <span v-for="n in visibleLineNumbers" :key="n">{{ n }}</span>
          </div>
        </div>
        <div class="editor-stage">
          <div v-if="canHighlightLive" ref="highlightRef" class="syntax-layer" aria-hidden="true">
            <pre
              class="syntax-inner"
              :style="{ height: editWindow.totalHeight + 'px', paddingTop: editWindow.topPad + 'px' }"
            ><template v-for="row in tokenizedWindow" :key="row.lineIndex"><span v-for="(tok, ti) in row.tokens" :key="ti" :class="tok.kind">{{ tok.text }}</span>{{ '\n' }}</template></pre>
          </div>
          <textarea
            ref="editorRef"
            v-model="content"
            :class="{ 'with-syntax': canHighlightLive }"
            aria-label="远程文本"
            autocomplete="off"
            spellcheck="false"
            :wrap="wrap ? 'soft' : 'off'"
            :readonly="busy"
            @scroll="syncScroll"
          />
        </div>
      </div>

      <div class="between">
        <small :class="{ error: bytes > 1048576 }"
          >UTF-8 · {{ lineCount }} 行 · {{ original.includes('\r\n') ? 'CRLF' : 'LF' }} ·
          {{ bytes.toLocaleString() }} 字节</small
        >
        <small v-if="status" class="saved-msg">{{ status }}</small>
        <small v-else>上限 1 MiB · Ctrl+F 查找替换 · Ctrl+G 跳行 · {{ file.name ? 'Ctrl+S 保存' : '输入文件名创建' }}</small>
      </div>
      <div v-if="!connected" class="disconnect-bar between">
        <p class="error">连接已断开。关闭前请复制需要保留的内容。</p>
        <button type="button" class="secondary" @click="copyAll">
          <Check v-if="copied" /><Copy v-else />{{ copied ? '已复制' : '复制内容' }}
        </button>
      </div>
      <div v-else class="actions">
        <button v-if="backup" type="button" class="secondary" :title="backup" :disabled="busy || dirty" @click="restoreBackup">载入上一版</button>
        <button
          v-if="file.name"
          type="button"
          class="secondary"
          :disabled="busy || !dirty || bytes > 1048576"
          title="覆盖保存回当前文件 · Ctrl+S"
          @click="saveOverwrite()"
        >
          <Save />{{ busy ? '保存中…' : '直接保存' }}
        </button>
        <input
          v-model.trim="name"
          :disabled="busy"
          placeholder="输入同一目录下的新文件名"
          aria-label="新文件名"
          maxlength="255"
        />
        <button class="primary" :disabled="busy || invalidName || name === file.name || bytes > 1048576">
          <Save />{{ busy ? '保存中…' : file.name ? '另存为' : '创建文件' }}
        </button>
      </div>
    </form>
    <p v-if="error" role="alert" class="error">{{ error }}</p>
  </Modal>
  <FileHistory
    v-if="showHistory"
    :file="file"
    :current="content"
    :dirty="dirty"
    @close="showHistory = false"
    @restore="applyHistory"
  />
</template>
<style scoped>
.text-editor {
  width: min(980px, 95vw);
}
.editor-head {
  gap: 10px;
  margin-bottom: 10px;
  flex-wrap: wrap;
}
.toolbar-btns {
  flex-wrap: wrap;
  gap: 5px;
}
.lang-select {
  width: 112px !important;
  flex: none;
  padding: 4px 8px !important;
  font-size: 12px;
}
.path {
  display: block;
  color: var(--blue);
  overflow-wrap: anywhere;
  max-height: 44px;
  overflow: auto;
}
.mini-btn {
  padding: 4px 8px;
  font-size: 12px;
}
.flag-btn {
  padding: 4px 7px;
  font: 600 11.5px var(--mono);
  flex: none;
}
.mini-btn[aria-pressed='true'],
.flag-btn[aria-pressed='true'] {
  background: var(--soft);
  color: var(--blue);
  border-color: var(--accent);
}
.find-bar {
  margin-bottom: 8px;
  gap: 5px;
}
.find-bar input {
  padding: 5px 8px;
  font-size: 12px;
}
.match-num {
  white-space: nowrap;
  font-family: var(--mono);
}
.editor-shell {
  display: flex;
  height: clamp(200px, 52vh, 640px);
  border: 1px solid var(--line);
  border-radius: 8px;
  overflow: hidden;
  background: var(--field);
  margin-bottom: 10px;
}
.editor-stage {
  position: relative;
  flex: 1;
  min-width: 0;
  height: 100%;
  overflow: hidden;
}
.syntax-layer,
.editor-stage textarea {
  position: absolute;
  inset: 0;
  margin: 0;
  padding: 9px 10px;
  font: 13.5px/22px var(--mono);
  letter-spacing: 0;
  font-variant-ligatures: none;
  tab-size: 4;
  white-space: pre;
  overflow: auto;
  border: none;
  border-radius: 0;
}
.syntax-layer {
  pointer-events: none;
  color: var(--ink);
  overflow: hidden;
}
.syntax-inner {
  margin: 0;
  font: inherit;
  letter-spacing: inherit;
  font-variant-ligatures: none;
  white-space: pre;
  box-sizing: border-box;
}
.gutter-inner {
  display: flex;
  flex-direction: column;
  box-sizing: border-box;
}
.gutter-inner span {
  height: 22px;
  line-height: 22px;
}
.editor-stage textarea {
  width: 100%;
  height: 100%;
  resize: none;
  user-select: text;
  background: transparent;
}
.editor-stage textarea.with-syntax {
  color: transparent;
  caret-color: var(--ink);
}
.editor-stage textarea.with-syntax::selection {
  background: color-mix(in srgb, var(--accent) 32%, transparent);
}
.editor-stage textarea:focus-visible {
  outline: none;
}
.fold-view {
  display: block;
  overflow: auto;
  padding: 6px 0;
  font: 13px/1.6 var(--mono);
  user-select: text;
}
.fold-line {
  display: flex;
  align-items: flex-start;
  padding: 0 10px 0 4px;
  min-height: 21px;
}
.fold-line:hover {
  background: var(--hover);
}
.fold-ln {
  width: 42px;
  flex: none;
  text-align: right;
  padding-right: 6px;
  color: var(--muted);
  user-select: none;
}
.fold-toggle,
.fold-spacer {
  width: 18px;
  height: 20px;
  padding: 0;
  flex: none;
  color: var(--muted);
}
.fold-code {
  white-space: pre;
  flex: 1;
}
.fold-pill {
  margin-left: 8px;
  padding: 0 7px;
  font-size: 11px;
  border-radius: 99px;
  background: var(--soft);
  color: var(--blue);
  border: 1px solid color-mix(in srgb, var(--accent) 35%, var(--line));
}
.keyword { color: var(--blue); }
.string { color: var(--green); }
.comment { color: var(--muted); }
.number { color: var(--warn); }
.key { color: #c084fc; }
.tag { color: var(--danger); }
.gutter {
  flex: none;
  min-width: 44px;
  padding: 9px 8px 9px 6px;
  background: var(--side);
  border-right: 1px solid var(--line);
  color: var(--muted);
  font: 13.5px/22px var(--mono);
  text-align: right;
  overflow: hidden;
  user-select: none;
}
.saved-msg {
  color: var(--green);
}
.conflict-box {
  display: grid;
  gap: 6px;
  padding: 8px 10px;
  margin-bottom: 8px;
  border-radius: 9px;
  border: 1px solid color-mix(in srgb, var(--amber) 45%, var(--line));
  background: color-mix(in srgb, var(--amber) 8%, var(--page));
}
.conflict-title {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--amber);
}
.conflict-diff {
  max-height: 150px;
  overflow: auto;
  border-radius: 6px;
  background: var(--card);
  border: 1px solid var(--line);
  font-family: var(--mono);
  font-size: 11.5px;
}
.diff-row {
  display: grid;
  grid-template-columns: 48px 36px minmax(0, 1fr);
  gap: 6px;
  padding: 1px 6px;
  white-space: pre;
}
.diff-row.remote {
  background: color-mix(in srgb, var(--red) 12%, transparent);
}
.diff-row.local {
  background: color-mix(in srgb, var(--green) 12%, transparent);
}
.diff-sign {
  font-weight: 600;
  opacity: 0.85;
}
.diff-ln {
  color: var(--muted);
  text-align: right;
}
.disconnect-bar {
  margin-top: 14px;
  gap: 12px;
}
.disconnect-bar .error {
  margin-top: 0;
}
</style>
