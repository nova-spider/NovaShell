<script setup lang="ts">
import { computed, onMounted, shallowRef } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { FolderOpen, Keyboard, Lock, Monitor, Moon, Palette, Shield, Sliders, Sun, Info } from 'lucide-vue-next'
import Modal from './Modal.vue'
import { hashLockPin } from './crypto'
import { defaultHighlightRules } from './highlight'
import {
  defaultShortcutDefs,
  defaultTerminalFont,
  fontPresets,
  formatKeyEvent,
  terminalSchemes,
  type Preferences,
  type ThemeMode,
} from './model'

interface ConfigInfo {
  path: string
  dir: string
  portable: boolean
}

const props = defineProps<{
  settings: Preferences
  shortcuts: readonly (readonly [string, string])[]
  hasLockPin?: boolean
}>()
const emit = defineEmits<{
  close: []
  clearHistory: []
  setLockPin: [pin: { salt: string; hash: string } | null]
}>()
const tab = shallowRef<'appearance' | 'behavior' | 'safety' | 'shortcuts' | 'updates'>('appearance')
const pinDraft = shallowRef('')
const pinMsg = shallowRef('')
const defaultLogDir = shallowRef('')
const cfgInfo = shallowRef<ConfigInfo>()
const recordingId = shallowRef('')

onMounted(async () => {
  if (!isTauri()) return
  try {
    defaultLogDir.value = await invoke<string>('log_default_dir')
  } catch {}
  try {
    cfgInfo.value = await invoke<ConfigInfo>('config_info')
  } catch {}
})
async function openConfigDir() {
  if (!isTauri()) return
  try {
    await invoke('config_open_dir')
  } catch {}
}
function recordShortcut(id: string, e: KeyboardEvent) {
  if (e.code === 'Escape') {
    recordingId.value = ''
    return
  }
  const combo = formatKeyEvent(e)
  if (!combo || !combo.includes('+')) return
  e.preventDefault()
  e.stopPropagation()
  props.settings.customShortcuts = { ...props.settings.customShortcuts, [id]: combo }
  recordingId.value = ''
}
function resetShortcuts() {
  props.settings.customShortcuts = {}
  recordingId.value = ''
}
async function chooseLogDir() {
  if (!isTauri()) return
  try {
    const dir = await invoke<string | null>('log_choose_dir')
    if (dir) props.settings.logDir = dir
  } catch {}
}
async function openLogDir() {
  if (!isTauri()) return
  try {
    await invoke('log_open_dir', { dir: props.settings.logDir || null })
  } catch {}
}
async function savePin() {
  if (pinDraft.value.length < 4) {
    pinMsg.value = '锁屏口令至少需要 4 位字符'
    return
  }
  const hashed = await hashLockPin(pinDraft.value)
  pinDraft.value = ''
  pinMsg.value = '锁屏口令已更新（仅保存加盐哈希）'
  emit('setLockPin', hashed)
}
function clearPin() {
  pinDraft.value = ''
  pinMsg.value = '已清除锁屏口令（锁屏后点击即可解锁）'
  emit('setLockPin', null)
}
const selectedPreset = computed({
  get: () =>
    fontPresets.find((p) => p.value === props.settings.terminalFontFamily)?.value ?? '__custom__',
  set: (value: string) => {
    if (value !== '__custom__') props.settings.terminalFontFamily = value
  },
})
const themeOptions: { id: ThemeMode; label: string; icon: typeof Monitor }[] = [
  { id: 'system', label: '跟随系统', icon: Monitor },
  { id: 'light', label: '浅色模式', icon: Sun },
  { id: 'dark', label: '深色模式', icon: Moon },
]
function resetFonts() {
  props.settings.uiFontSize = 13
  props.settings.fontSize = 14
  props.settings.lineHeight = 1.2
  props.settings.terminalFontFamily = defaultTerminalFont
}
function resetHighlights() {
  props.settings.highlightRules = defaultHighlightRules.map((r) => ({ ...r }))
}
</script>

<template>
  <Modal class="settings-modal" title="偏好设置" @close="emit('close')">
    <template #icon><Sliders class="hero-icon" /></template>
    <div class="settings-tabs" role="tablist" aria-label="设置分类">
      <button type="button" role="tab" :aria-selected="tab === 'appearance'" @click="tab = 'appearance'">
        <Palette :size="15" />外观字体
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'behavior'" @click="tab = 'behavior'">
        <Sliders :size="15" />终端面板
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'safety'" @click="tab = 'safety'">
        <Shield :size="15" />安全日志
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'shortcuts'" @click="tab = 'shortcuts'">
        <Keyboard :size="15" />快捷键
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'updates'" @click="tab = 'updates'">
        <Info :size="15" />关于与更新
      </button>
    </div>

    <div v-if="tab === 'appearance'" class="stack settings-body">
      <div class="field-group">
        <span class="group-label">应用主题</span>
        <div class="segmented" role="group" aria-label="应用主题模式">
          <button
            v-for="opt in themeOptions"
            :key="opt.id"
            type="button"
            :aria-pressed="settings.themeMode === opt.id"
            @click="settings.themeMode = opt.id"
          >
            <component :is="opt.icon" :size="15" />{{ opt.label }}
          </button>
        </div>
      </div>

      <label class="between">
        <span>布局密度</span>
        <select v-model="settings.density" class="control-select">
          <option value="compact">紧凑（高信息密度）</option>
          <option value="comfortable">标准（推荐）</option>
          <option value="spacious">宽松（触控/大屏）</option>
        </select>
      </label>

      <label class="between">
        <span>终端配色方案</span>
        <select v-model="settings.terminalScheme" class="control-select">
          <option v-for="s in terminalSchemes" :key="s.id" :value="s.id">{{ s.label }}</option>
        </select>
      </label>

      <div class="divider" />

      <div class="between">
        <h3>字体与字号</h3>
        <button type="button" class="link-btn" @click="resetFonts">恢复默认</button>
      </div>

      <label class="between">
        <span>界面全局字号 · {{ settings.uiFontSize }} px</span>
        <input type="range" class="range" v-model.number="settings.uiFontSize" min="12" max="16" step="1" />
      </label>

      <label class="between">
        <span>终端字号 · {{ settings.fontSize }} px</span>
        <input type="range" class="range" v-model.number="settings.fontSize" min="11" max="26" step="1" />
      </label>

      <label class="between">
        <span>终端行高 · {{ settings.lineHeight.toFixed(1) }}</span>
        <input type="range" class="range" v-model.number="settings.lineHeight" min="1.0" max="1.6" step="0.1" />
      </label>

      <label class="between">
        <span>等宽字体预设</span>
        <select v-model="selectedPreset" class="control-select">
          <option v-for="p in fontPresets" :key="p.value" :value="p.value">{{ p.label }}</option>
          <option value="__custom__">自定义字体</option>
        </select>
      </label>

      <label class="field">
        <span>自定义等宽字体栈（同步应用于终端、SFTP 路径与监控数字）</span>
        <input
          v-model="settings.terminalFontFamily"
          spellcheck="false"
          maxlength="160"
          placeholder='Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace'
        />
      </label>

      <label class="between">光标形状
        <select class="control-select" v-model="settings.cursorStyle">
          <option value="block">方块</option><option value="bar">竖线</option><option value="underline">下划线</option>
        </select>
      </label>
      <label class="check"><input type="checkbox" v-model="settings.blink" />终端光标闪烁</label>
      <label class="check"><input type="checkbox" v-model="settings.webglRenderer" />启用 WebGL GPU 加速渲染（重启生效；默认关闭以禁用 WebView2 GPU 显存池，节省约 300~450 MB 内存）</label>
    </div>

    <div v-else-if="tab === 'behavior'" class="stack settings-body">
      <label class="between">
        <span>关闭主窗口时</span>
        <select class="control-select" aria-label="关闭主窗口时" v-model="settings.closeAction">
          <option value="ask">每次询问</option>
          <option value="tray">最小化到系统托盘</option>
          <option value="exit">退出程序</option>
        </select>
      </label>
      <label class="between">
        <span>连接 SSH 默认右侧栏</span>
        <select v-model="settings.autoOpenDock" class="control-select">
          <option value="files">SFTP 文件（含资源概览）</option>
          <option value="metrics">系统信息监控</option>
          <option value="tunnels">隧道管理面板</option>
          <option value="">不自动打开</option>
        </select>
      </label>

      <label class="between">
        <span>终端右键行为</span>
        <select v-model="settings.rightClick" class="control-select">
          <option value="menu">弹出右键菜单</option>
          <option value="paste-plain">直接粘贴（纯文本）</option>
          <option value="paste-raw">直接粘贴（保留原格式）</option>
        </select>
      </label>

      <label class="between">
        <span>终端保留滚屏行数</span>
        <select v-model.number="settings.scrollback" class="control-select">
          <option v-for="n in [1000, 5000, 8000, 15000, 50000]" :key="n" :value="n">{{ n }} 行</option>
        </select>
      </label>

      <div class="divider" />

      <label class="check">
        <input type="checkbox" v-model="settings.smartCopyPaste" />智能 Ctrl+C / Ctrl+V（选中文字时 Ctrl+C
        复制，无选区发送 ^C 中断。Ctrl+V 直接粘贴，Vim 等全屏程序中请用 Ctrl+Shift+V 粘贴）
      </label>
      <label class="check">
        <input type="checkbox" v-model="settings.sftpFollowTerminal" />SFTP 默认自动跟随终端目录
      </label>
      <label class="check">
        <input type="checkbox" v-model="settings.copyOnSelect" />选中终端文字时自动复制到剪贴板
      </label>
      <label class="check">
        <input type="checkbox" v-model="settings.confirmMultilinePaste" />粘贴多行内容或控制字符前弹出确认
      </label>
      <label class="check">
        <input type="checkbox" v-model="settings.confirmClose" />关闭运行中的终端标签前弹出确认
      </label>

      <div class="divider" />

      <label class="check">
        <input type="checkbox" v-model="settings.autoTailLogs" />执行 tail -f、docker logs、kubectl logs、journalctl 等命令时自动进入日志阅读模式
      </label>
      <div class="between">
        <label class="check">
          <input type="checkbox" v-model="settings.keywordHighlight" />终端日志关键词自动高亮（全屏 TUI 自动跳过）
        </label>
        <button type="button" class="link-btn" @click="resetHighlights">重置规则</button>
      </div>
      <div v-if="settings.keywordHighlight" class="rules-grid">
        <label v-for="r in settings.highlightRules" :key="r.id" class="check rule-chip">
          <input type="checkbox" v-model="r.enabled" />
          <i class="dot" :class="r.color" />
          <span>{{ r.label }}</span>
        </label>
      </div>

      <div class="between">
        <label class="check">
          <input type="checkbox" v-model="settings.commandAssist" />输入命令时显示历史与常用命令补全建议
        </label>
        <button type="button" class="link-btn" @click="emit('clearHistory')">清空历史</button>
      </div>

      <label class="check">
        <input type="checkbox" v-model="settings.showQuickBar" />终端底部常驻显示分组快捷命令栏
      </label>
    </div>

    <div v-else-if="tab === 'safety'" class="stack settings-body">
      <label class="between">
        <span>高危命令拦截保护（rm -rf / reboot / mkfs 等）</span>
        <select v-model="settings.dangerGuard" class="control-select">
          <option value="prod">仅「生产环境」主机拦截</option>
          <option value="all">所有终端均拦截</option>
          <option value="off">关闭拦截</option>
        </select>
      </label>

      <label class="check">
        <input type="checkbox" v-model="settings.autoReconnect" />断网 / 休眠唤醒后自动重连已保存凭据的 SSH 会话（含
        tmux 自动接回）
      </label>

      <label class="between">
        <span>SSH 心跳保活间隔（Keepalive）</span>
        <select v-model.number="settings.keepaliveSec" class="control-select">
          <option :value="15">每 15 秒（弱网推荐）</option>
          <option :value="30">每 30 秒（默认）</option>
          <option :value="60">每 60 秒</option>
          <option :value="0">关闭心跳</option>
        </select>
      </label>

      <label class="between">
        <span>长耗时命令完成提醒阈值</span>
        <select v-model.number="settings.longCmdNotifySec" class="control-select">
          <option :value="10">超过 10 秒提醒</option>
          <option :value="15">超过 15 秒提醒（默认）</option>
          <option :value="30">超过 30 秒提醒</option>
          <option :value="60">超过 60 秒提醒</option>
          <option :value="0">关闭提醒</option>
        </select>
      </label>

      <div class="divider" />

      <label class="check">
        <input type="checkbox" v-model="settings.autoLog" />自动录制所有新会话的终端输出日志（按主机与日期落盘）
      </label>
      <div class="row log-dir-row">
        <input
          v-model="settings.logDir"
          :placeholder="defaultLogDir || '默认保存至 文档\\NovaShell-Logs'"
          aria-label="日志目录"
          spellcheck="false"
        />
        <button type="button" class="secondary" title="选择目录" @click="chooseLogDir">
          <FolderOpen :size="15" />
        </button>
        <button type="button" class="secondary" @click="openLogDir">打开目录</button>
      </div>

      <div class="divider" />

      <div class="field-group">
        <span class="group-label row"
          ><Lock :size="14" />离开工位锁屏口令（Ctrl+Shift+L 一键锁屏）·
          {{ hasLockPin ? '已设置口令' : '未设置口令' }}</span
        >
        <form class="row" @submit.prevent="savePin">
          <input
            v-model="pinDraft"
            type="password"
            autocomplete="new-password"
            placeholder="输入 4 位以上解锁口令"
            aria-label="设置锁屏口令"
          />
          <button class="secondary" :disabled="pinDraft.length < 4">保存口令</button>
          <button v-if="hasLockPin" type="button" class="danger" @click="clearPin">清除</button>
        </form>
        <small v-if="pinMsg">{{ pinMsg }}</small>
      </div>

      <div class="divider" />

      <div class="between cfg-box">
        <div class="fill">
          <div class="row">
            <strong>配置自动落盘</strong>
            <span class="cfg-badge">{{ cfgInfo?.portable ? '便携模式 (Portable)' : '标准模式' }}</span>
          </div>
          <small class="clip" style="display: block; margin-top: 3px" :title="cfgInfo?.path">
            {{ cfgInfo?.path || '程序同目录创建 portable.flag 可启用 U 盘便携模式' }}
          </small>
        </div>
        <button type="button" class="secondary" @click="openConfigDir">打开配置目录</button>
      </div>
    </div>

    <slot v-else-if="tab === 'updates'" name="updates" />
    <div v-else class="stack settings-body shortcuts-list">
      <div class="between">
        <small>点击任意快捷键即可按组合键自定义（须含 Ctrl/Alt 修饰键，Esc 取消）</small>
        <button type="button" class="link-btn" @click="resetShortcuts">恢复默认</button>
      </div>
      <div v-for="def in defaultShortcutDefs" :key="def.id" class="between shortcut-row">
        <span>{{ def.label }}</span>
        <button
          type="button"
          class="shortcut-btn"
          :class="{ recording: recordingId === def.id }"
          @click="recordingId = recordingId === def.id ? '' : def.id"
          @keydown="recordingId === def.id && recordShortcut(def.id, $event)"
        >
          <kbd>{{ recordingId === def.id ? '请按下组合键…' : settings.customShortcuts[def.id] || def.defaultKey }}</kbd>
        </button>
      </div>
    </div>
  </Modal>
</template>

<style scoped>
.settings-modal {
  width: min(600px, 94vw);
}
.settings-tabs {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 4px;
  padding: 4px;
  border-radius: 9px;
  background: var(--page);
  margin-bottom: 16px;
}
.log-dir-row {
  gap: 6px;
}
.log-dir-row button {
  padding: 7px 10px;
  font-size: 12px;
}
.settings-tabs button {
  color: var(--muted);
  font-size: 12.5px;
  padding: 6px 8px;
}
.settings-tabs button[aria-selected='true'] {
  background: var(--card);
  color: var(--blue);
  font-weight: 600;
  box-shadow: 0 1px 3px #0002;
}
.settings-body {
  gap: 13px;
}
.field-group {
  display: grid;
  gap: 8px;
}
.group-label {
  color: var(--sub);
  font-size: 12.5px;
}
.segmented {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
}
.segmented button {
  border: 1px solid var(--line);
  background: var(--field);
  color: var(--sub);
  padding: 7px 8px;
  font-size: 12.5px;
}
.segmented button[aria-pressed='true'] {
  border-color: var(--accent);
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.control-select {
  width: 220px;
  flex: none;
  padding: 6px 10px;
}
.range {
  width: 170px;
  cursor: pointer;
}
.link-btn {
  padding: 2px 6px;
  font-size: 12px;
  color: var(--blue);
}
.divider {
  margin: 4px 0;
}
.shortcuts-list {
  gap: 6px;
}
.shortcut-row {
  padding: 6px 2px;
  border-bottom: 1px solid var(--line);
}
.shortcut-row:last-child {
  border-bottom: none;
}
.shortcut-btn {
  padding: 2px;
}
.shortcut-btn.recording kbd {
  border-color: var(--accent);
  background: var(--soft);
  color: var(--blue);
}
.cfg-box {
  gap: 10px;
  padding: 9px 11px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
}
.cfg-badge {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  background: var(--soft);
  color: var(--blue);
}
.rules-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.rule-chip {
  padding: 5px 9px;
  border-radius: 7px;
  border: 1px solid var(--line);
  background: var(--page);
  font-size: 12px;
}
.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}
.dot.red {
  background: #f05252;
}
.dot.amber {
  background: #e3a008;
}
.dot.green {
  background: #10b981;
}
.dot.cyan {
  background: #06b6d4;
}
.dot.magenta {
  background: #c084fc;
}
</style>
