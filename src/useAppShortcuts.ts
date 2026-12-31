import { onMounted, onUnmounted } from 'vue'
import { defaultShortcutDefs, formatKeyEvent } from './model'

export const APP_SHORTCUT_LEGEND = [
  ['命令面板', 'Ctrl Shift P'],
  ['新建连接', 'Ctrl Shift N'],
  ['搜索主机', 'Ctrl Shift F'],
  ['复制所选', 'Ctrl Shift C'],
  ['粘贴（保留原格式）', 'Ctrl Shift V'],
  ['粘贴（纯文本）', 'Ctrl Shift Alt V'],
  ['终端内查找', 'Ctrl Shift G'],
  ['左右 / 上下 / 四宫格分屏', 'Ctrl Shift D / E / 4'],
  ['SFTP / 系统监控', 'Ctrl Shift S / M'],
  ['收起或展开主机栏', 'Ctrl Shift B'],
  ['离开工位一键锁屏', 'Ctrl Shift L'],
  ['重新连接当前会话', 'Ctrl Shift R'],
  ['放大 / 缩小 / 重置字号', 'Ctrl + / - / 0'],
  ['切换标签 / 移动标签顺序', 'Alt ←/→ · Alt Shift ←/→'],
  ['关闭终端', 'Ctrl Shift W'],
] as const

export interface AppShortcutHandlers {
  isBlocked: () => boolean
  hasCurrentTab: () => boolean
  hasRemoteTab: () => boolean
  getBinding: (id: string) => string
  cycleTab: (delta: -1 | 1) => void
  activateTabIndex: (idx: number) => boolean
  adjustFontSize: (action: 'inc' | 'dec' | 'reset') => void
  openPalette: () => void
  pastePlain: () => void
  openCreate: () => void
  focusSearch: () => void
  toggleSidebar: () => void
  lockScreen: () => void
  toggleFind: () => void
  splitH: () => void
  splitV: () => void
  splitGrid: () => void
  toggleSftp: () => void
  toggleMetrics: () => void
  reconnectCurrent: () => void
  closeCurrent: () => void
}

function blockBrowserContextMenu(e: MouseEvent) {
  if (e.defaultPrevented) return
  const target = e.target as HTMLElement | null
  if (
    target &&
    ((target instanceof HTMLInputElement &&
      !['checkbox', 'radio', 'range', 'button', 'submit'].includes(target.type) &&
      !target.readOnly) ||
      (target instanceof HTMLTextAreaElement &&
        !target.readOnly &&
        !target.classList.contains('xterm-helper-textarea')) ||
      target.isContentEditable)
  ) {
    return
  }
  e.preventDefault()
}

function blockBrowserZoom(e: WheelEvent) {
  if (e.ctrlKey) e.preventDefault()
}

export function resolveShortcutBinding(custom: Record<string, string>, id: string): string {
  return custom[id] || defaultShortcutDefs.find((d) => d.id === id)?.defaultKey || ''
}

/** Registers global keyboard shortcuts and suppresses unwanted WebView2 reload/context/zoom defaults. */
export function useAppShortcuts(handlers: AppShortcutHandlers) {
  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return
    // Prevent accidental WebView reload/print/view-source from dropping live SSH sessions.
    if (
      e.code === 'F5' ||
      (e.ctrlKey && !e.shiftKey && !e.altKey && ['KeyP', 'KeyU'].includes(e.code)) ||
      (e.ctrlKey && !e.shiftKey && !e.altKey && e.code === 'KeyR' && !handlers.hasCurrentTab())
    ) {
      e.preventDefault()
      return
    }
    if (handlers.isBlocked() || document.querySelector('dialog[open]')) return
    if (e.altKey && !e.ctrlKey && !e.shiftKey && ['ArrowLeft', 'ArrowRight'].includes(e.code)) {
      handlers.cycleTab(e.code === 'ArrowLeft' ? -1 : 1)
    } else if (e.ctrlKey && !e.shiftKey && !e.altKey && /^Digit[1-9]$/.test(e.code)) {
      if (!handlers.activateTabIndex(Number(e.code.slice(5)) - 1)) return
    } else if (
      e.ctrlKey &&
      !e.shiftKey &&
      !e.altKey &&
      ['Equal', 'NumpadAdd', 'Minus', 'NumpadSubtract', 'Digit0', 'Numpad0'].includes(e.code)
    ) {
      if (e.code === 'Equal' || e.code === 'NumpadAdd') handlers.adjustFontSize('inc')
      else if (e.code === 'Minus' || e.code === 'NumpadSubtract') handlers.adjustFontSize('dec')
      else handlers.adjustFontSize('reset')
    } else if (e.ctrlKey && e.code === 'KeyK' && !handlers.hasCurrentTab()) {
      handlers.openPalette()
    } else if (e.ctrlKey && e.shiftKey && e.altKey && e.code === 'KeyV') {
      handlers.pastePlain()
    } else {
      const pressed = formatKeyEvent(e)
      if (!pressed) return
      if (pressed === handlers.getBinding('palette')) handlers.openPalette()
      else if (pressed === handlers.getBinding('create')) handlers.openCreate()
      else if (pressed === handlers.getBinding('search')) handlers.focusSearch()
      else if (pressed === handlers.getBinding('sidebar')) handlers.toggleSidebar()
      else if (pressed === handlers.getBinding('lock')) handlers.lockScreen()
      else if (pressed === handlers.getBinding('find')) handlers.toggleFind()
      else if (pressed === handlers.getBinding('splitH')) handlers.splitH()
      else if (pressed === handlers.getBinding('splitV')) handlers.splitV()
      else if (pressed === handlers.getBinding('splitGrid')) handlers.splitGrid()
      else if (pressed === handlers.getBinding('sftp') && handlers.hasRemoteTab()) handlers.toggleSftp()
      else if (pressed === handlers.getBinding('metrics') && handlers.hasRemoteTab()) handlers.toggleMetrics()
      else if (pressed === handlers.getBinding('reconnect') && handlers.hasCurrentTab()) handlers.reconnectCurrent()
      else if (pressed === handlers.getBinding('close') && handlers.hasCurrentTab()) handlers.closeCurrent()
      else return
    }
    e.preventDefault()
    e.stopPropagation()
  }

  onMounted(() => {
    window.addEventListener('keydown', onKeydown, true)
    window.addEventListener('contextmenu', blockBrowserContextMenu)
    window.addEventListener('wheel', blockBrowserZoom, { passive: false })
  })

  onUnmounted(() => {
    window.removeEventListener('keydown', onKeydown, true)
    window.removeEventListener('contextmenu', blockBrowserContextMenu)
    window.removeEventListener('wheel', blockBrowserZoom)
  })
}
