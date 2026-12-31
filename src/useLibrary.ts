import { computed, onScopeDispose, reactive, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { defaultHighlightRules, type HighlightRule } from './highlight'
import {
  builtins,
  defaultTerminalFont,
  profile,
  key,
  label,
  vaulted,
  localShells,
  terminalSchemes,
  type Host,
  type Snippet,
  type Preferences,
  type ThemeMode,
  type TerminalScheme,
  type ConnectionStats,
  type HostUsageRecord,
  type SceneLayout,
  type WorkspaceScene,
} from './model'
import { privateCommand } from './safety'
import { askConfirm } from './useConfirm'

function read<T>(name: string, fallback: T): T {
  try {
    return JSON.parse(localStorage.getItem(name) ?? 'null') ?? fallback
  } catch {
    return fallback
  }
}
export function useLibrary(notify: (s: string) => void) {
  function store(name: string, value: unknown) {
    try {
      localStorage.setItem(name, JSON.stringify(value))
    } catch {
      notify('本地存储空间不足，请先导出并精简主机列表。')
    }
  }
  const rows = read<unknown[]>('hosts', [])
  const hosts = shallowRef(
    (Array.isArray(rows) ? rows : []).map((h) => profile(h, true)).filter((v): v is Host => !!v),
  )
  const old = read<Partial<Preferences>>('preferences', {})
  const validRightClick = (v: unknown): v is Preferences['rightClick'] =>
    v === 'menu' || v === 'paste-plain' || v === 'paste-raw'
  const validDock = (v: unknown): v is Preferences['autoOpenDock'] =>
    v === '' || v === 'files' || v === 'metrics' || v === 'tunnels'
  const validTheme = (v: unknown): v is ThemeMode => v === 'system' || v === 'light' || v === 'dark'
  const validScheme = (v: unknown): v is TerminalScheme =>
    terminalSchemes.some((s) => s.id === v)

  const media =
    typeof window !== 'undefined' && typeof window.matchMedia === 'function'
      ? window.matchMedia('(prefers-color-scheme: dark)')
      : undefined
  const systemDark = shallowRef(media ? media.matches : true)
  const onMediaChange = (e: MediaQueryListEvent) => {
    systemDark.value = e.matches
  }
  media?.addEventListener('change', onMediaChange)
  onScopeDispose(() => media?.removeEventListener('change', onMediaChange))

  const initialThemeMode: ThemeMode = validTheme(old.themeMode)
    ? old.themeMode
    : typeof old.dark === 'boolean'
      ? old.dark
        ? 'dark'
        : 'light'
      : 'system'
  const initialDark =
    initialThemeMode === 'dark' || (initialThemeMode === 'system' && systemDark.value)

  const savedRules = Array.isArray(old.highlightRules)
    ? old.highlightRules
        .filter(
          (r): r is HighlightRule =>
            !!r &&
            typeof r.id === 'string' &&
            typeof r.label === 'string' &&
            typeof r.pattern === 'string' &&
            ['red', 'amber', 'green', 'cyan', 'magenta'].includes(r.color) &&
            typeof r.enabled === 'boolean',
        )
        .slice(0, 12)
    : []

  const settings = reactive<Preferences>({
    themeMode: initialThemeMode,
    dark: initialDark,
    density: old.density === 'compact' || old.density === 'spacious' ? old.density : 'comfortable',
    terminalScheme: validScheme(old.terminalScheme) ? old.terminalScheme : 'auto',
    uiFontSize: Math.min(16, Math.max(12, Number(old.uiFontSize) || 13)),
    terminalFontFamily:
      typeof old.terminalFontFamily === 'string' && old.terminalFontFamily.trim()
        ? old.terminalFontFamily.trim().slice(0, 160)
        : defaultTerminalFont,
    fontSize: Math.min(26, Math.max(11, Number(old.fontSize) || 14)),
    lineHeight: Math.min(1.6, Math.max(1.0, Number(old.lineHeight) || 1.2)),
    scrollback: Math.min(50000, Math.max(1000, Number(old.scrollback) || 5000)),
    webglRenderer: old.webglRenderer ?? false,
    cursorStyle: old.cursorStyle === 'bar' || old.cursorStyle === 'underline' ? old.cursorStyle : 'block',
    blink: old.blink ?? true,
    closeAction: old.closeAction === 'tray' || old.closeAction === 'exit' ? old.closeAction : 'ask',
    confirmClose: old.confirmClose ?? true,
    copyOnSelect: old.copyOnSelect ?? false,
    rightClick: validRightClick(old.rightClick) ? old.rightClick : 'menu',
    confirmMultilinePaste: old.confirmMultilinePaste ?? true,
    autoOpenDock: (old.autoOpenDock as string) === 'both' ? 'files' : validDock(old.autoOpenDock) ? old.autoOpenDock : 'files',
    sftpFollowTerminal: old.sftpFollowTerminal ?? true,
    keywordHighlight: old.keywordHighlight ?? true,
    highlightRules: savedRules.length
      ? savedRules.map((r) => ({ ...r }))
      : defaultHighlightRules.map((r) => ({ ...r })),
    autoTailLogs: old.autoTailLogs ?? true,
    commandAssist: old.commandAssist ?? true,
    autoReconnect: old.autoReconnect ?? true,
    keepaliveSec: [0, 15, 30, 60].includes(Number(old.keepaliveSec)) ? Number(old.keepaliveSec) : 30,
    dangerGuard:
      old.dangerGuard === 'all' || old.dangerGuard === 'off' || old.dangerGuard === 'prod'
        ? old.dangerGuard
        : 'prod',
    longCmdNotifySec: [0, 10, 15, 30, 60].includes(Number(old.longCmdNotifySec))
      ? Number(old.longCmdNotifySec)
      : 15,
    autoLog: old.autoLog ?? false,
    logDir: typeof old.logDir === 'string' ? old.logDir.slice(0, 512) : '',
    showQuickBar: old.showQuickBar ?? false,
    smartCopyPaste: old.smartCopyPaste ?? true,
    customShortcuts:
      old.customShortcuts && typeof old.customShortcuts === 'object' ? { ...old.customShortcuts } : {},
  })
  const rawBookmarks = read<Record<string, unknown>>('bookmarks', {})
  const bookmarks = shallowRef<Record<string, string[]>>(
    rawBookmarks && typeof rawBookmarks === 'object'
      ? Object.fromEntries(
          Object.entries(rawBookmarks).map(([k, v]) => [
            k,
            Array.isArray(v) ? v.filter((p): p is string => typeof p === 'string' && p.startsWith('/')).slice(0, 20) : [],
          ]),
        )
      : {},
  )
  function toggleBookmark(hostKey: string, dir: string) {
    if (!hostKey || !dir.startsWith('/')) return false
    const list = bookmarks.value[hostKey] ?? []
    const exists = list.includes(dir)
    const next = exists ? list.filter((p) => p !== dir) : [dir, ...list].slice(0, 20)
    bookmarks.value = { ...bookmarks.value, [hostKey]: next }
    return !exists
  }
  const lockPin = shallowRef<{ salt: string; hash: string } | null>(
    read<{ salt: string; hash: string } | null>('lockPin', null),
  )
  const rawScenes = read<unknown[]>('scenes', [])
  const scenes = shallowRef<WorkspaceScene[]>(
    Array.isArray(rawScenes)
      ? rawScenes
          .filter((s): s is WorkspaceScene => {
            if (!s || typeof s !== 'object') return false
            const r = s as Record<string, unknown>
            return (
              typeof r.id === 'string' &&
              typeof r.name === 'string' &&
              Array.isArray(r.hostKeys) &&
              r.hostKeys.length > 0 &&
              ['single', 'split-h', 'split-v', 'grid'].includes(String(r.layout))
            )
          })
          .slice(0, 24)
      : [],
  )
  function saveScene(name: string, hostKeys: string[], layout: SceneLayout, details: Pick<WorkspaceScene, "directories" | "ratio" | "visibleCount"> = {}): WorkspaceScene | null {
    const cleanName = name.trim().slice(0, 40)
    const cleanKeys = hostKeys.filter(Boolean).slice(0, 8)
    if (!cleanName || !cleanKeys.length) return null
    const scene: WorkspaceScene = {
      id: typeof crypto !== 'undefined' && 'randomUUID' in crypto ? crypto.randomUUID() : String(Date.now()),
      name: cleanName,
      ...details,
      hostKeys: cleanKeys,
      layout,
      createdAt: Date.now(),
    }
    scenes.value = [scene, ...scenes.value.filter((s) => s.name !== cleanName)].slice(0, 24)
    return scene
  }
  function deleteScene(id: string) {
    scenes.value = scenes.value.filter((s) => s.id !== id)
  }
  watch(lockPin, (v) => store('lockPin', v))
  watch(bookmarks, (v) => store('bookmarks', v))
  watch(scenes, (v) => store('scenes', v))
  const rawGroups = read<unknown[]>('groups', [])
  const customGroups = shallowRef<string[]>(
    Array.isArray(rawGroups)
      ? [
          ...new Set(
            rawGroups
              .filter((g): g is string => typeof g === 'string')
              .map((g) => g.trim().slice(0, 32))
              .filter(Boolean),
          ),
        ]
      : [],
  )
  const groupNames = computed(() => {
    const names = new Set<string>(customGroups.value)
    for (const h of hosts.value) {
      if (h.group) names.add(h.group)
    }
    return [...names]
  })
  const commands = read<Snippet[]>('snippets', builtins)
  const snippets = shallowRef(
    Array.isArray(commands)
      ? commands.filter((s) => s && typeof s.name === 'string' && typeof s.command === 'string')
      : builtins,
  )
  const rawCmdHistory = read<unknown[]>('commandHistory', [])
  const commandHistory = shallowRef<string[]>(
    Array.isArray(rawCmdHistory)
      ? rawCmdHistory.filter((c): c is string => typeof c === 'string' && c.trim().length > 0 && !privateCommand(c)).slice(0, 300)
      : [],
  )
  function recordCommand(raw: string) {
    const cmd = raw.trim()
    if (
      cmd.length < 2 ||
      cmd.length > 260 ||
      privateCommand(raw) ||
      /[\x00-\x1f\x7f]/.test(raw)
    )
      return
    commandHistory.value = [cmd, ...commandHistory.value.filter((c) => c !== cmd)].slice(0, 300)
  }
  function clearCommandHistory() {
    commandHistory.value = []
  }
  const history = read<string[]>('recent', [])
  const recentKeys = shallowRef(Array.isArray(history) ? history : [])
  const recent = computed(() =>
    recentKeys.value
      .map((k) => [...localShells, ...hosts.value].find((h) => key(h) === k))
      .filter((h): h is Host => !!h),
  )
  interface StoredStats {
    total: number
    daily: Record<string, number>
    byHost: Record<string, HostUsageRecord>
  }
  const rawStats = read<Partial<StoredStats>>('stats', {})
  const stats = shallowRef<StoredStats>({
    total: Number(rawStats.total) || 0,
    daily: rawStats.daily && typeof rawStats.daily === 'object' ? { ...rawStats.daily } : {},
    byHost: rawStats.byHost && typeof rawStats.byHost === 'object' ? { ...rawStats.byHost } : {},
  })
  function dayKey(date: Date) {
    const y = date.getFullYear()
    const m = String(date.getMonth() + 1).padStart(2, '0')
    const d = String(date.getDate()).padStart(2, '0')
    return `${y}-${m}-${d}`
  }
  const connectionStats = computed<ConnectionStats>(() => {
    const now = new Date()
    const todayKey = dayKey(now)
    const daily: ConnectionStats['daily'] = []
    let weekTotal = 0
    for (let offset = 6; offset >= 0; offset--) {
      const d = new Date(now)
      d.setDate(now.getDate() - offset)
      const k = dayKey(d)
      const count = Number(stats.value.daily[k]) || 0
      weekTotal += count
      daily.push({ date: k, label: k.slice(5), count })
    }
    const allTargets = [...hosts.value, ...localShells]
    const topHosts = Object.entries(stats.value.byHost)
      .filter(([, rec]) => rec && rec.count > 0)
      .sort((a, b) => b[1].count - a[1].count || b[1].lastAt - a[1].lastAt)
      .slice(0, 5)
      .map(([k, rec]) => ({
        key: k,
        label: rec.label,
        endpoint: rec.endpoint,
        count: rec.count,
        lastAt: rec.lastAt,
        host: allTargets.find((h) => key(h) === k),
      }))
    return {
      total: stats.value.total,
      today: Number(stats.value.daily[todayKey]) || 0,
      weekTotal,
      daily,
      topHosts,
    }
  })
  watch(
    [() => settings.themeMode, systemDark],
    ([mode, sys]) => {
      settings.dark = mode === 'dark' || (mode === 'system' && sys)
    },
    { immediate: true },
  )
  watch(
    settings,
    (s) => {
      document.documentElement.classList.toggle('dark', s.dark)
      document.documentElement.dataset.density = s.density
      document.documentElement.style.setProperty('--ui-size', `${s.uiFontSize}px`)
      document.documentElement.style.setProperty('--mono', s.terminalFontFamily)
      store('preferences', s)
      if ('isTauri' in globalThis) void invoke('set_theme', { dark: s.dark }).catch(() => {})
    },
    { immediate: true },
  )
  watch(hosts, (v) => store('hosts', v))
  watch(customGroups, (v) => store('groups', v))
  watch(recentKeys, (v) => store('recent', v))
  watch(stats, (v) => store('stats', v))
  watch(snippets, (v) => store('snippets', v))
  watch(commandHistory, (v) => store('commandHistory', v))

  // Atomic disk persistence (%APPDATA%\NovaShell\config.json or portable data\config.json)
  let diskTimer = 0
  let hydratedFromDisk = false
  async function flushDiskSave() {
    if (!isTauri() || !hydratedFromDisk || !diskTimer) return
    window.clearTimeout(diskTimer)
    diskTimer = 0
    const snapshot = {
      hosts: hosts.value,
      groups: customGroups.value,
      snippets: snippets.value,
      bookmarks: bookmarks.value,
      scenes: scenes.value,
      preferences: { ...settings },
    }
    await invoke('config_save', { json: JSON.stringify(snapshot, null, 2) }).catch(() => {})
  }
  function scheduleDiskSave() {
    if (!isTauri() || !hydratedFromDisk) return
    window.clearTimeout(diskTimer)
    diskTimer = window.setTimeout(flushDiskSave, 600)
  }
  if (isTauri()) {
    void invoke<string | null>('config_load')
      .then((raw) => {
        if (raw && !hosts.value.length) {
          try {
            const disk = JSON.parse(raw) as Record<string, unknown>
            if (Array.isArray(disk.hosts) && disk.hosts.length) {
              hosts.value = disk.hosts.map((h) => profile(h, true)).filter((v): v is Host => !!v)
            }
            if (Array.isArray(disk.groups) && !customGroups.value.length) {
              customGroups.value = disk.groups.filter((g): g is string => typeof g === 'string' && !!g.trim())
            }
            if (Array.isArray(disk.snippets) && disk.snippets.length) {
              snippets.value = disk.snippets.filter(
                (s): s is Snippet => !!s && typeof s.name === 'string' && typeof s.command === 'string',
              )
            }
            if (disk.bookmarks && typeof disk.bookmarks === 'object' && !Object.keys(bookmarks.value).length) {
              bookmarks.value = disk.bookmarks as Record<string, string[]>
            }
            if (Array.isArray(disk.scenes) && !scenes.value.length) {
              scenes.value = (disk.scenes as WorkspaceScene[]).slice(0, 24)
            }
          } catch {}
        }
      })
      .catch(() => {})
      .finally(() => {
        hydratedFromDisk = true
      })
    watch([hosts, customGroups, snippets, bookmarks, scenes, settings], scheduleDiskSave, { deep: true })
    onScopeDispose(() => window.clearTimeout(diskTimer))
  }
  const lookup = (h: Host) => hosts.value.find((e) => key(e) === key(h))
  function save(h: Host, previous?: Host) {
    const data = profile(h, true)
    if (!data) return
    if (data.group && !customGroups.value.includes(data.group)) {
      customGroups.value = [...customGroups.value, data.group]
    }
    hosts.value = [
      data,
      ...hosts.value.filter((e) => key(e) !== key(h) && (!previous || key(e) !== key(previous))),
    ]
  }
  function createGroup(name: string) {
    const clean = name.trim().slice(0, 32)
    if (!clean || clean === '未分组') return false
    if (!customGroups.value.includes(clean)) {
      customGroups.value = [...customGroups.value, clean]
    }
    return true
  }
  function renameGroup(oldName: string, nextName: string) {
    const clean = nextName.trim().slice(0, 32)
    if (!clean || clean === '未分组' || clean === oldName) return false
    customGroups.value = [...new Set(customGroups.value.map((g) => (g === oldName ? clean : g)))]
    if (!customGroups.value.includes(clean)) customGroups.value = [...customGroups.value, clean]
    hosts.value = hosts.value.map((h) => (h.group === oldName ? { ...h, group: clean } : h))
    return true
  }
  function deleteGroup(name: string) {
    customGroups.value = customGroups.value.filter((g) => g !== name)
    hosts.value = hosts.value.map((h) => (h.group === name ? { ...h, group: '' } : h))
  }
  function moveHostToGroup(h: Host, group: string) {
    const clean = group === '未分组' ? '' : group.trim().slice(0, 32)
    if (clean && !customGroups.value.includes(clean)) {
      customGroups.value = [...customGroups.value, clean]
    }
    hosts.value = hosts.value.map((e) => (key(e) === key(h) ? { ...e, group: clean } : e))
  }
  function used(h: Host) {
    const k = key(h)
    const today = dayKey(new Date())
    const nextDaily = { ...stats.value.daily, [today]: (Number(stats.value.daily[today]) || 0) + 1 }
    const dailyKeys = Object.keys(nextDaily).sort()
    if (dailyKeys.length > 30) {
      for (const oldKey of dailyKeys.slice(0, dailyKeys.length - 30)) delete nextDaily[oldKey]
    }
    const prevRec = stats.value.byHost[k]
    const nextByHost = {
      ...stats.value.byHost,
      [k]: {
        count: (prevRec?.count || 0) + 1,
        lastAt: Date.now(),
        label: label(h),
        endpoint: h.local ? '本机 · ' + h.local : `${h.user}@${h.host}:${h.port}`,
      },
    }
    stats.value = {
      total: stats.value.total + 1,
      daily: nextDaily,
      byHost: nextByHost,
    }
    if (!h.local && !lookup(h)) return
    recentKeys.value = [k, ...recentKeys.value.filter((item) => item !== k)].slice(0, 5)
  }
  async function remove(h: Host) {
    if (
      !(await askConfirm({
        title: '移除主机',
        message: `确定移除主机「${label(h)}」${vaulted(h) ? '并同步清除 Windows 凭据管理器中保存的密码' : ''}？`,
        confirmText: '确认移除',
        danger: true,
      }))
    )
      return false
    try {
      if (vaulted(h)) await invoke('forget', { host: h.host, port: h.port, user: h.user })
      hosts.value = hosts.value.filter((e) => key(e) !== key(h))
      recentKeys.value = recentKeys.value.filter((k) => k !== key(h))
      return true
    } catch (e) {
      notify(String(e))
      return false
    }
  }
  return {
    flushDiskSave,
    hosts,
    groupNames,
    lookup,
    save,
    remove,
    createGroup,
    renameGroup,
    deleteGroup,
    moveHostToGroup,
    settings,
    snippets,
    commandHistory,
    recordCommand,
    clearCommandHistory,
    bookmarks,
    toggleBookmark,
    scenes,
    saveScene,
    deleteScene,
    lockPin,
    recent,
    connectionStats,
    used,
    clearRecent: () => (recentKeys.value = []),
  }
}
