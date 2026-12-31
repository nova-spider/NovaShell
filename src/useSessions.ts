import { computed, ref, shallowRef } from 'vue'
import { stage } from './api/ssh'
import { label, type Tab, type Host, type Credentials } from './model'

type Slot = Tab & { slot: string }
export function useSessions() {
  const tabs = ref<Slot[]>([])
  const active = shallowRef('')
  const companion = shallowRef('')
  const vertical = shallowRef(false)
  const gridSlots = ref<string[]>([])
  const current = computed(() => tabs.value.find((t) => t.slot === active.value))
  const isGrid = computed(() => gridSlots.value.length >= 2)
  const visible = (t: Slot) =>
    !!current.value &&
    (gridSlots.value.length >= 2
      ? gridSlots.value.includes(t.slot)
      : t.slot === active.value || t.slot === companion.value)
  function activate(slot: string) {
    if (slot && !tabs.value.some((t) => t.slot === slot)) return
    if (!slot) {
      companion.value = ''
      gridSlots.value = []
      active.value = ''
      return
    }
    if (gridSlots.value.length >= 2) {
      if (gridSlots.value.includes(slot)) {
        active.value = slot
        return
      }
      gridSlots.value = []
    }
    if (slot === companion.value && active.value) companion.value = active.value
    else if (!active.value) companion.value = ''
    active.value = slot
  }
  function start(h: Host, secret?: Credentials, retry?: string) {
    const id = crypto.randomUUID()
    stage(id, secret)
    const old = tabs.value.find((t) => t.slot === retry)
    if (old) {
      stage(old.id)
      tabs.value[tabs.value.indexOf(old)] = {
        ...h,
        slot: old.slot,
        id,
        state: 'starting',
        cwd: undefined,
        tmuxSession: old.tmuxSession,
      }
      activate(old.slot)
    } else {
      tabs.value.push({ ...h, id, slot: id, state: 'starting' })
      activate(id)
    }
  }
  function status(id: string, state: Tab['state']) {
    const tab = tabs.value.find((t) => t.id === id)
    if (tab) tab.state = state
  }
  function close(slot: string, confirmClose: boolean) {
    const i = tabs.value.findIndex((t) => t.slot === slot)
    if (i === -1) return
    const t = tabs.value[i]
    if (
      confirmClose &&
      t.state !== 'ended' &&
      !confirm('关闭 ' + label(t) + '？该会话和正在进行的传输将中止。')
    )
      return
    stage(t.id)
    tabs.value.splice(i, 1)
    if (gridSlots.value.includes(slot)) {
      const nextGrid = gridSlots.value.filter((s) => s !== slot)
      gridSlots.value = nextGrid.length >= 2 ? nextGrid : []
    }
    if (active.value === slot) {
      active.value =
        gridSlots.value[0] ||
        companion.value ||
        tabs.value[Math.min(i, tabs.value.length - 1)]?.slot ||
        ''
      companion.value = ''
    } else if (companion.value === slot) companion.value = ''
  }
  function split(other: string, stacked: boolean) {
    if (!current.value || other === active.value || (other && !tabs.value.some((t) => t.slot === other)))
      return
    gridSlots.value = []
    companion.value = other
    vertical.value = stacked
  }
  function addToGrid(slot: string) {
    if (!current.value || !tabs.value.some((t) => t.slot === slot)) return
    const base =
      gridSlots.value.length >= 2
        ? [...gridSlots.value]
        : [active.value, ...(companion.value ? [companion.value] : [])]
    if (!base.includes(slot)) base.push(slot)
    if (base.length >= 2) {
      gridSlots.value = base.slice(0, 4)
      companion.value = ''
    }
  }
  function removeFromGrid(slot: string) {
    if (gridSlots.value.length >= 2) {
      const next = gridSlots.value.filter((s) => s !== slot)
      gridSlots.value = next.length >= 2 ? next : []
      if (active.value === slot) active.value = next[0] || ''
    } else if (companion.value) {
      if (slot === companion.value) companion.value = ''
      else if (slot === active.value) {
        active.value = companion.value
        companion.value = ''
      }
    }
  }
  function toggleGrid() {
    if (!current.value) return false
    if (gridSlots.value.length >= 2) {
      gridSlots.value = []
      return false
    }
    const candidates = [
      active.value,
      ...(companion.value ? [companion.value] : []),
      ...tabs.value.map((t) => t.slot),
    ]
    const unique = [...new Set(candidates)].slice(0, 4)
    if (unique.length < 2) return false
    gridSlots.value = unique
    companion.value = ''
    return true
  }
  function reorder(fromSlot: string, toSlot: string) {
    if (!fromSlot || !toSlot || fromSlot === toSlot) return
    const from = tabs.value.findIndex((t) => t.slot === fromSlot)
    const to = tabs.value.findIndex((t) => t.slot === toSlot)
    if (from === -1 || to === -1) return
    const next = [...tabs.value]
    const [moved] = next.splice(from, 1)
    next.splice(to, 0, moved)
    tabs.value = next
  }
  function moveStep(slot: string, delta: -1 | 1) {
    const idx = tabs.value.findIndex((t) => t.slot === slot)
    if (idx === -1) return
    const target = idx + delta
    if (target < 0 || target >= tabs.value.length) return
    reorder(slot, tabs.value[target].slot)
  }
  function cycle(step: number) {
    const ids = ['', ...tabs.value.map((t) => t.slot)]
    activate(ids[(ids.indexOf(active.value) + step + ids.length) % ids.length])
  }
  return {
    tabs,
    current,
    active,
    companion,
    vertical,
    gridSlots,
    isGrid,
    visible,
    activate,
    start,
    status,
    close,
    split,
    addToGrid,
    removeFromGrid,
    toggleGrid,
    reorder,
    moveStep,
    cycle,
  }
}
