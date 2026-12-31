<script setup lang="ts">
import { computed, watch, nextTick, onBeforeUnmount, onMounted, shallowRef, useTemplateRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ArrowDown, Check, Copy, Eraser, Pause, Play, Square } from 'lucide-vue-next'
import { focusLog, keywordPattern, logLevels, logParts, logSeverity } from './logs'
import Modal from './Modal.vue'
import type { RemoteText } from './model'

const props = defineProps<{ file?: RemoteText; readTerminal?: () => string; sessionName?: string; followingTail?: boolean }>()
const emit = defineEmits<{ close: []; detach: []; interrupt: [] }>()

function onKey(event: KeyboardEvent) {
  const inInput = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement
  if (props.followingTail && event.ctrlKey && !event.shiftKey && !event.altKey && event.code === 'KeyC' &&
      !inInput && !window.getSelection()?.toString()) {
    event.preventDefault()
    event.stopPropagation()
    if (!event.repeat) emit('interrupt')
    return
  }
  if (!inInput && !event.ctrlKey && !event.altKey && !event.metaKey) {
    if (event.code === 'Space') {
      event.preventDefault()
      if (!event.repeat) toggle()
    } else if (event.code === 'End' && frozen.value !== undefined) {
      event.preventDefault()
      resumeFollow()
    }
  }
}

const compact = shallowRef(true)
const wrap = shallowRef(true)
const highlightOnly = shallowRef(false)
const query = shallowRef('')
const keywords = shallowRef(keywordPattern(''))
watch(query, value => {
  keywords.value = keywordPattern(value, keywords.value.terms)
})
function removeKeyword(color: number) {
  query.value = keywords.value.terms.filter(term => term.color !== color)
    .map(term => term.text.replace(/[,，]/g, '\\$&')).join(', ')
}

const level = shallowRef('')
const snapshot = shallowRef('')
const frozen = shallowRef<string>()
const frozenRawSnapshot = shallowRef('')
const pauseReason = shallowRef<'' | 'scroll' | 'manual'>('')
const baselineLength = shallowRef(0)
const copied = shallowRef(false)
const error = shallowRef('')
const stamp = shallowRef('')
const output = useTemplateRef<HTMLPreElement>('output')
let copyTimer = 0
let autoScrollUntil = 0

function sliceFromBaseline(text: string): string {
  if (!baselineLength.value || text.length < baselineLength.value) return text
  return text.slice(baselineLength.value).replace(/^\r?\n/, '')
}

function splitLines(text: string): string[] {
  if (!text) return []
  const lines = text.split(/\r?\n/)
  if (lines.at(-1) === '') lines.pop()
  return lines
}

function countLines(text: string): number {
  if (!text) return 0
  let n = 1
  let end = text.length
  if (text.charCodeAt(end - 1) === 10) end--
  if (end > 0 && text.charCodeAt(end - 1) === 13) end--
  if (end === 0) return 0
  for (let i = 0; i < end; i++) {
    if (text.charCodeAt(i) === 10) n++
  }
  return n
}

const pendingNewLines = computed(() =>
  frozen.value === undefined
    ? 0
    : Math.max(0, countLines(sliceFromBaseline(snapshot.value)) - countLines(frozen.value)),
)
const hasPendingUpdates = computed(
  () => frozen.value !== undefined && (pendingNewLines.value > 0 || snapshot.value !== frozenRawSnapshot.value),
)
const pendingBadgeText = computed(() =>
  pendingNewLines.value > 0 ? `+${pendingNewLines.value}` : hasPendingUpdates.value ? '有新日志' : '',
)

const entries = computed(() => {
  const text = frozen.value ?? sliceFromBaseline(snapshot.value)
  return splitLines(text).map(raw => ({ raw, level: logSeverity(raw)?.level }))
})
const matched = computed(() => {
  const pattern = keywords.value
  return !pattern.regex || highlightOnly.value ? entries.value : entries.value.filter(row => pattern.matches(row.raw))
})
const counts = computed(() => {
  const result: Record<string, number> = {}
  for (const row of matched.value) if (row.level) result[row.level] = (result[row.level] ?? 0) + 1
  return result
})
const filtered = computed(() => matched.value.filter(row => !level.value || row.level === level.value).slice(-1500))
const display = computed(() => {
  // Bound DOM growth for very frequent matches, prioritizing recent output.
  const budget = { remaining: 6000 }
  const pattern = keywords.value
  const lines = filtered.value.slice().reverse().map(({ raw }) => {
    const short = compact.value ? focusLog(raw) : raw
    // A second match in the message must not conceal a keyword in the prefix.
    let showRaw = false
    if (pattern.regex && short !== raw) {
      const original = raw.toLowerCase()
      const visible = short.toLowerCase()
      showRaw = pattern.terms.some(({ text }) => {
        const word = text.toLowerCase()
        return !visible.includes(word) && original.includes(word)
      })
    }
    return logParts(showRaw ? raw : short, pattern, budget)
  }).reverse()
  return { lines, limited: !budget.remaining }
})

let timer = 0
let closed = false

async function bottom() {
  autoScrollUntil = performance.now() + 140
  await nextTick()
  if (output.value && !closed) {
    autoScrollUntil = performance.now() + 140
    output.value.scrollTop = output.value.scrollHeight
  }
}

async function update() {
  try {
    const text = props.readTerminal ? props.readTerminal() : await invoke<string>('sftp_log_tail', { ...props.file })
    if (closed) return
    if (text.length < baselineLength.value) baselineLength.value = 0
    const changed = text !== snapshot.value
    snapshot.value = text
    error.value = ''
    stamp.value = new Date().toLocaleTimeString()
    if (changed && frozen.value === undefined) await bottom()
  } catch (cause) {
    if (!closed) error.value = String(cause)
  } finally {
    if (!closed) timer = window.setTimeout(update, error.value ? 8000 : props.readTerminal ? 500 : 2000)
  }
}

function pauseFollow(reason: 'scroll' | 'manual') {
  if (frozen.value !== undefined) return
  frozen.value = sliceFromBaseline(snapshot.value)
  frozenRawSnapshot.value = snapshot.value
  pauseReason.value = reason
}

function resumeFollow() {
  if (frozen.value === undefined) return
  frozen.value = undefined
  frozenRawSnapshot.value = ''
  pauseReason.value = ''
  void bottom()
}

function toggle() {
  if (frozen.value === undefined) pauseFollow('manual')
  else resumeFollow()
}

function clearView() {
  baselineLength.value = snapshot.value.length
  if (frozen.value !== undefined) frozen.value = ''
}

function onWheel(event: WheelEvent) {
  const el = output.value
  if (!el || el.scrollHeight <= el.clientHeight + 8) return
  if (event.deltaY < 0 && frozen.value === undefined) {
    pauseFollow('scroll')
  }
}

function onScroll() {
  const el = output.value
  if (!el || performance.now() < autoScrollUntil) return
  const distFromBottom = el.scrollHeight - (el.scrollTop + el.clientHeight)
  if (frozen.value === undefined) {
    if (el.scrollHeight > el.clientHeight + 8 && distFromBottom > 24) {
      pauseFollow('scroll')
    }
  } else if (pauseReason.value === 'scroll' && distFromBottom <= 8) {
    // User scrolled back to the bottom after a scroll-triggered pause: seamlessly resume following.
    resumeFollow()
  }
}

watch([compact, wrap, level, query, highlightOnly], () => {
  if (frozen.value === undefined) void bottom()
})

async function copyFiltered() {
  if (!filtered.value.length) return
  try {
    await navigator.clipboard.writeText(filtered.value.map(row => row.raw).join('\n'))
    copied.value = true
    window.clearTimeout(copyTimer)
    copyTimer = window.setTimeout(() => (copied.value = false), 1800)
  } catch {
    error.value = '无法写入剪贴板，请手动选中复制'
  }
}

async function save() {
  try {
    await invoke('export_text', { kind: 'scrollback', data: filtered.value.map(row => row.raw).join('\n') })
  } catch (e) { error.value = String(e) }
}

onMounted(update)
onBeforeUnmount(() => {
  closed = true
  window.clearTimeout(timer)
  window.clearTimeout(copyTimer)
})
</script>

<template>
  <Modal @keydown="onKey" class="log-viewer" :title="file ? '实时日志 · ' + file.name : '终端日志 · ' + sessionName" @close="$emit('close')">
    <div class="row controls">
      <button
        type="button"
        class="follow-btn"
        :class="frozen === undefined ? 'is-live' : 'is-paused'"
        :aria-pressed="frozen !== undefined"
        :title="frozen === undefined ? '当前正在实时跟随最新日志，点击或按 Space 暂停' : '当前已暂停滚动，点击或按 Space / End 恢复跟随'"
        @click="toggle"
      >
        <span v-if="frozen === undefined" class="live-dot" aria-hidden="true" />
        <Play v-else :size="13" />
        <span>{{ frozen === undefined ? '暂停跟随' : '恢复跟随' }}</span>
        <span v-if="pendingBadgeText" class="new-badge">{{ pendingBadgeText }}</span>
      </button>
      <button v-if="followingTail" type="button" class="danger-btn" title="发送 Ctrl+C 停止跟踪并关闭窗口" @click="emit('interrupt')">
        <Square :size="12" />停止跟踪
      </button>
      <button v-if="followingTail" type="button" class="secondary" title="仅关闭日志弹窗，让命令继续在终端中运行" @click="emit('detach')">
        后台运行
      </button>
      <input v-model="query" type="text" aria-label="日志关键词" maxlength="2048" placeholder="多个关键词用逗号分隔，如 Timeout, 订单号" title="最多 8 个关键词，用中文或英文逗号分隔。查找逗号请用 \," />
      <button type="button" class="secondary mode" :aria-pressed="highlightOnly" @click="highlightOnly = !highlightOnly" title="切换筛选和仅高亮模式">{{ highlightOnly ? '仅高亮' : '筛选并高亮' }}</button>
      <button type="button" class="secondary" :aria-pressed="compact" @click="compact = !compact" title="精简 Spring Boot 前缀，保留时间、级别和正文">{{ compact ? '查看原文' : '精简前缀' }}</button>
      <button type="button" class="secondary" :aria-pressed="wrap" @click="wrap = !wrap">{{ wrap ? '横向滚动' : '自动换行' }}</button>
      <button type="button" class="secondary" title="清空当前视图，仅显示此后新增日志" @click="clearView"><Eraser :size="13" />清屏</button>
      <button type="button" class="secondary" :disabled="!filtered.length" title="复制当前筛选结果到剪贴板" @click="copyFiltered">
        <Check v-if="copied" :size="13" /><Copy v-else :size="13" />{{ copied ? '已复制' : '复制' }}
      </button>
      <button type="button" class="secondary" :disabled="!filtered.length" @click="save">导出筛选原文</button>
    </div>

    <div v-if="keywords.terms.length" class="row keywords" aria-label="高亮关键词">
      <small>{{ highlightOnly ? '保留上下文' : '匹配任一词' }}</small>
      <button v-for="term in keywords.terms" :key="term.color" class="hit" :data-hit="term.color"
        :title="'移除 ' + term.text" @click="removeKeyword(term.color)"><span class="clip">{{ term.text }}</span> ×</button>
      <small v-if="keywords.limited">仅使用前 8 个不同关键词</small>
      <button class="link-btn" @click="query = ''">清空关键词</button>
    </div>

    <div class="row levels" role="group" aria-label="日志级别">
      <button :aria-pressed="!level" @click="level = ''">全部 <b>{{ matched.length }}</b></button>
      <button v-for="name in logLevels" :key="name" :data-level="name" :aria-pressed="level === name"
        @click="level = level === name ? '' : name">{{ name }} <b>{{ counts[name] || 0 }}</b></button>
      <small v-if="display.limited">最多高亮最近 6000 处匹配</small>
    </div>

    <div v-if="frozen !== undefined" class="pause-banner between" role="status">
      <div class="row">
        <Pause :size="14" />
        <strong>已暂停自动跟随</strong>
        <span class="pause-detail">
          （{{ pauseReason === 'scroll' ? '检测到向上滚动，滚回底部可自动恢复' : '已手动暂停' }}<template v-if="pendingNewLines > 0"> · 后台已新增 <b>{{ pendingNewLines }}</b> 行日志</template><template v-else-if="hasPendingUpdates"> · 后台有新的滚动日志</template>）
        </span>
      </div>
      <button type="button" class="resume-pill" @click="resumeFollow">
        <ArrowDown :size="13" />立即恢复跟随
      </button>
    </div>

    <div class="log-stage">
      <pre ref="output" :class="{ nowrap: !wrap, paused: frozen !== undefined }" @wheel="onWheel" @scroll="onScroll"
      ><template v-if="display.lines.length"><template v-for="(parts, i) in display.lines" :key="i">{{ i ? '\n' : '' }}<span v-for="(part, j) in parts" :key="j" :data-level="part.level" :class="{ hit: !!part.hit }" :data-hit="part.hit">{{ part.text }}</span></template></template><template v-else>{{ stamp ? '没有匹配行' : '正在读取…' }}</template></pre>

      <button
        v-if="frozen !== undefined"
        type="button"
        class="floating-resume"
        @click="resumeFollow"
      >
        <ArrowDown :size="14" />
        <span>回到底部并恢复跟随</span>
        <span v-if="pendingBadgeText" class="float-badge">{{ pendingBadgeText }}</span>
      </button>
    </div>

    <div class="row summary">
      <small class="row">
        <span class="state-chip" :class="frozen === undefined ? 'live' : 'paused'">
          {{ frozen !== undefined ? '已暂停滚动' : '实时跟随中' }}
        </span>
        <span>{{ filtered.length }} 行 · {{ file ? '尾部 128 KiB，每 2 秒刷新' : followingTail ? '关闭窗口或按 Esc / Ctrl+C 自动终止跟踪 · Space 暂停/恢复' : '当前终端缓冲区 · Space 暂停/恢复' }} · 最多 1500 行</span>
      </small>
      <small>{{ compact ? '精简模式' : '原文模式' }} · {{ wrap ? '自动换行' : '横向滚动' }} · {{ stamp }}</small>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
  </Modal>
</template>

<style scoped>
.log-viewer { width: 96vw; max-width: 96vw; height: 92vh; }
.log-viewer[open] { display: flex; flex-direction: column; }
.controls, .summary { flex-wrap: wrap; gap: 8px; }
.summary { justify-content: space-between; color: var(--muted); }
.controls input { flex: 1 1 180px; min-width: 130px; }

.follow-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: 7px;
  font-weight: 600;
  font-size: 12.5px;
  border: 1px solid transparent;
  transition: background 0.15s ease, border-color 0.15s ease, transform 0.12s ease;
}
.follow-btn.is-live {
  background: color-mix(in srgb, var(--green) 14%, var(--card));
  border-color: color-mix(in srgb, var(--green) 42%, var(--line));
  color: var(--green);
}
.follow-btn.is-live:hover {
  background: color-mix(in srgb, var(--green) 22%, var(--card));
}
.follow-btn.is-paused {
  background: var(--warn);
  border-color: var(--warn);
  color: #fff;
  box-shadow: 0 2px 10px color-mix(in srgb, var(--warn) 38%, transparent);
}
.follow-btn.is-paused:hover {
  filter: brightness(1.06);
}
.live-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--green);
}
.new-badge, .float-badge {
  padding: 1px 6px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
  background: rgba(0, 0, 0, 0.24);
  color: #fff;
}
.danger-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 6px 11px;
  border-radius: 7px;
  font-weight: 600;
  font-size: 12.5px;
  background: color-mix(in srgb, var(--danger) 13%, var(--card));
  border: 1px solid color-mix(in srgb, var(--danger) 42%, var(--line));
  color: var(--danger);
}
.danger-btn:hover {
  background: color-mix(in srgb, var(--danger) 22%, var(--card));
}

.pause-banner {
  margin-top: 10px;
  padding: 7px 12px;
  border-radius: 8px;
  border: 1px solid color-mix(in srgb, var(--warn) 55%, var(--line));
  background: color-mix(in srgb, var(--warn) 14%, var(--card));
  color: var(--ink);
  font-size: 12.5px;
  gap: 8px;
  flex-wrap: wrap;
}
.pause-banner strong { color: var(--warn); }
.pause-detail { color: var(--sub); font-size: 12px; }
.resume-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 11px;
  border-radius: 999px;
  font-size: 12px;
  font-weight: 600;
  background: var(--warn);
  color: #fff;
}
.resume-pill:hover { filter: brightness(1.06); }

.log-stage {
  position: relative;
  flex: 1;
  min-height: 100px;
  display: flex;
  margin: 10px 0;
}
.floating-resume {
  position: absolute;
  right: 22px;
  bottom: 18px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 8px 14px;
  border-radius: 999px;
  background: var(--accent);
  color: #fff;
  font-size: 12.5px;
  font-weight: 600;
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.28);
  z-index: 3;
}
.floating-resume:hover {
  background: var(--accent-hover);
  transform: translateY(-1px);
}

.state-chip {
  padding: 2px 7px;
  border-radius: 999px;
  font-weight: 600;
  font-size: 11.5px;
}
.state-chip.live {
  background: color-mix(in srgb, var(--green) 15%, transparent);
  color: var(--green);
}
.state-chip.paused {
  background: color-mix(in srgb, var(--warn) 18%, transparent);
  color: var(--warn);
}

.levels { gap: 6px; margin-top: 10px; flex-wrap: wrap; }
.levels button { font: 600 12px var(--mono); border: 1px solid var(--line); border-radius: 6px; padding: 4px 9px; }
.levels b { font-weight: 500; margin-left: 4px; }
.levels button[aria-pressed="true"], .mode[aria-pressed="true"] { border-color: currentColor; background: color-mix(in srgb, currentColor 9%, transparent); }
[data-level="FATAL"] { color: #a21975; }
[data-level="ERROR"] { color: var(--danger); }
[data-level="WARN"] { color: #995300; }
[data-level="INFO"] { color: #007458; }
[data-level="DEBUG"] { color: var(--blue); }
[data-level="TRACE"] { color: var(--muted); }
:global(.dark .log-viewer [data-level="FATAL"]) { color: #ff97da; }
:global(.dark .log-viewer [data-level="WARN"]) { color: #ffc269; }
:global(.dark .log-viewer [data-level="INFO"]) { color: var(--green); }
pre [data-level] { font-weight: 700; background: color-mix(in srgb, currentColor 10%, transparent); border-radius: 3px; }
.keywords { flex-wrap: wrap; gap: 6px; margin-top: 8px; color: var(--muted); }
.keywords .hit { display: flex; align-items: center; gap: 6px; max-width: 220px; padding: 3px 8px; border-radius: 6px; }
[data-hit="1"] { --light-hit: #ffdf68; --dark-hit: #725000; }
[data-hit="2"] { --light-hit: #93e9fe; --dark-hit: #07566c; }
[data-hit="3"] { --light-hit: #ffb8d6; --dark-hit: #842953; }
[data-hit="4"] { --light-hit: #96f0bf; --dark-hit: #146043; }
[data-hit="5"] { --light-hit: #d6c0ff; --dark-hit: #553890; }
[data-hit="6"] { --light-hit: #ffc18d; --dark-hit: #8d3b11; }
[data-hit="7"] { --light-hit: #bbd0ff; --dark-hit: #2e4691; }
[data-hit="8"] { --light-hit: #d6ef83; --dark-hit: #485c0a; }
.log-viewer .hit { color: #172033; background: var(--light-hit); border-radius: 3px; }
pre .hit[data-level] { text-decoration: underline; }
:global(html.dark .log-viewer .hit[data-hit]) { color: #fff; background: var(--dark-hit); }
pre {
  flex: 1; min-height: 100px; margin: 0; overflow: auto; white-space: pre-wrap;
  overflow-wrap: anywhere; background: var(--side); padding: 14px; font: 14px/1.65 var(--mono);
  border: 1px solid var(--line); border-radius: 8px; user-select: text; overflow-anchor: none;
}
pre.paused {
  border-color: color-mix(in srgb, var(--warn) 55%, var(--line));
}
pre.nowrap { white-space: pre; overflow-wrap: normal; }
</style>
