<script setup lang="ts">
import { nextTick, onBeforeUnmount, shallowRef, useTemplateRef, type Component } from 'vue'

export interface MenuItem {
  id: string
  label?: string
  hint?: string
  icon?: Component
  danger?: boolean
  disabled?: boolean
  checked?: boolean
  separator?: boolean
  action?: () => void
}

const anchor = useTemplateRef<HTMLSpanElement>('anchor')
const popover = useTemplateRef<HTMLDivElement>('popover')
const menu = useTemplateRef<HTMLDivElement>('menu')
const items = shallowRef<MenuItem[]>([])
const label = shallowRef('操作菜单')
const pos = shallowRef({ x: 0, y: 0 })
const hasNativeFocusgroup = typeof HTMLElement !== 'undefined' && 'focusGroup' in HTMLElement.prototype
let opener: HTMLElement | null = null
let openedByKeyboard = false
let isOpen = false

function onWindowKeydown(event: KeyboardEvent) {
  if (!isOpen) return
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopImmediatePropagation()
    close()
  }
}

function clampToViewport() {
  const el = popover.value
  if (!el) return
  const rect = el.getBoundingClientRect()
  const margin = 8
  const x = Math.max(margin, Math.min(pos.value.x, window.innerWidth - rect.width - margin))
  const y = Math.max(margin, Math.min(pos.value.y, window.innerHeight - rect.height - margin))
  el.style.left = `${x}px`
  el.style.top = `${y}px`
}

function enabledButtons(): HTMLButtonElement[] {
  if (!menu.value) return []
  return [...menu.value.querySelectorAll<HTMLButtonElement>('button')].filter(
    (btn) => !btn.disabled && btn.getAttribute('aria-disabled') !== 'true',
  )
}

async function open(x: number, y: number, list: MenuItem[], ariaLabel = '操作菜单', keyboard = false) {
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
  openedByKeyboard = keyboard
  items.value = list
  label.value = ariaLabel
  pos.value = { x, y }
  await nextTick()
  const el = popover.value
  if (!el) return
  if (anchor.value) {
    anchor.value.style.left = `${x}px`
    anchor.value.style.top = `${y}px`
  }
  try {
    if (el.matches(':popover-open')) el.hidePopover()
  } catch {}
  try {
    ;(el as HTMLElement & { showPopover: (opts?: { source?: Element }) => void }).showPopover({
      source: anchor.value ?? undefined,
    })
  } catch {
    el.showPopover()
  }
  await nextTick()
  clampToViewport()
  if (openedByKeyboard) {
    enabledButtons()[0]?.focus({ preventScroll: true })
  } else {
    menu.value?.focus({ preventScroll: true })
  }
}

function close() {
  const el = popover.value
  if (!el) return
  try {
    if (el.matches(':popover-open')) el.hidePopover()
  } catch {}
}

function onToggle(event: Event) {
  const toggleEvent = event as ToggleEvent
  if (toggleEvent.newState === 'open') {
    isOpen = true
    window.addEventListener('keydown', onWindowKeydown, true)
    clampToViewport()
  } else {
    isOpen = false
    window.removeEventListener('keydown', onWindowKeydown, true)
    if (opener && opener.isConnected) {
      opener.focus({ preventScroll: true })
      opener = null
    }
  }
}

function choose(item: MenuItem) {
  if (item.disabled || item.separator) return
  close()
  item.action?.()
}

function onPointerMove(event: PointerEvent) {
  const target = (event.target as HTMLElement | null)?.closest('button')
  if (target && !target.disabled && menu.value?.contains(target)) {
    target.focus({ preventScroll: true })
  }
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Tab') {
    close()
    return
  }
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close()
    return
  }
  if (hasNativeFocusgroup) return
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return
  const list = enabledButtons()
  if (!list.length) return
  const index = list.indexOf(document.activeElement as HTMLButtonElement)
  const next =
    event.key === 'Home'
      ? 0
      : event.key === 'End'
        ? list.length - 1
        : index < 0
          ? 0
          : (index + (event.key === 'ArrowUp' ? -1 : 1) + list.length) % list.length
  event.preventDefault()
  event.stopImmediatePropagation()
  list[next]?.focus({ preventScroll: true })
}

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onWindowKeydown, true)
  close()
})
defineExpose({ open, close })
</script>

<template>
  <span ref="anchor" class="menu-anchor" aria-hidden="true" />
  <div ref="popover" class="ctx-popover" popover="auto" @toggle="onToggle" @contextmenu.prevent>
    <div
      ref="menu"
      class="ctx-menu"
      tabindex="-1"
      focusgroup="menu nomemory"
      :role="hasNativeFocusgroup ? undefined : 'menu'"
      :aria-label="label"
      @keydown="onKeydown"
      @pointermove="onPointerMove"
    >
      <template v-for="item in items" :key="item.id">
        <hr v-if="item.separator" class="ctx-sep" aria-hidden="true" />
        <button
          v-else
          type="button"
          class="ctx-item"
          :class="{ danger: item.danger }"
          :role="item.checked !== undefined ? 'menuitemcheckbox' : hasNativeFocusgroup ? undefined : 'menuitem'"
          :aria-checked="item.checked"
          :disabled="item.disabled"
          @click="choose(item)"
        >
          <span class="ctx-slot" aria-hidden="true">
            <component :is="item.icon" v-if="item.icon" />
          </span>
          <span class="ctx-label">{{ item.label }}</span>
          <span v-if="item.hint" class="ctx-hint" aria-hidden="true">{{ item.hint }}</span>
        </button>
      </template>
    </div>
  </div>
</template>

<style scoped>
.menu-anchor {
  position: fixed;
  width: 0;
  height: 0;
  pointer-events: none;
}
.ctx-popover {
  position: fixed;
  inset: auto;
  margin: 0;
  padding: 5px;
  min-inline-size: 204px;
  max-inline-size: min(300px, calc(100vw - 16px));
  max-block-size: calc(100vh - 16px);
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--card);
  color: var(--ink);
  box-shadow: 0 14px 36px #0004;
}
.ctx-menu {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.ctx-sep {
  border: none;
  border-top: 1px solid var(--line);
  margin: 4px 6px;
}
.ctx-item {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: flex-start;
  gap: 9px;
  padding: 7px 10px;
  border-radius: 6px;
  font-size: 13px;
  color: var(--ink);
  text-align: left;
}
.ctx-item:hover:not(:disabled),
.ctx-item:focus-visible {
  background: var(--soft);
  color: var(--blue);
}
.ctx-item.danger {
  color: var(--danger);
}
.ctx-item.danger:hover:not(:disabled),
.ctx-item.danger:focus-visible {
  background: color-mix(in srgb, var(--danger) 12%, transparent);
  color: var(--danger);
}
.ctx-slot {
  width: 16px;
  height: 16px;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--muted);
}
.ctx-item:hover:not(:disabled) .ctx-slot,
.ctx-item:focus-visible .ctx-slot {
  color: currentColor;
}
.ctx-item.danger .ctx-slot {
  color: var(--danger);
}
.ctx-slot :deep(svg) {
  width: 15px;
  height: 15px;
}
.ctx-label {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.ctx-hint {
  margin-inline-start: auto;
  font-size: 11px;
  font-family: var(--mono);
  color: var(--muted);
}
@media (prefers-reduced-motion: no-preference) {
  .ctx-popover {
    opacity: 0;
    transition: opacity 0.1s, display 0.1s, overlay 0.1s;
    transition-behavior: allow-discrete;
  }
  .ctx-popover:popover-open {
    opacity: 1;
  }
}
</style>
