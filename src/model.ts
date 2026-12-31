import type { HighlightRule } from './highlight'
export type LocalShell = 'powershell' | 'cmd' | 'wsl'
export type HostProtocol = 'ssh' | 'rdp' | 'serial'
export type LayoutDensity = 'compact' | 'comfortable' | 'spacious'
export type HostEnv = '' | 'prod' | 'staging' | 'test' | 'dev'
export const hostEnvs: { id: HostEnv; label: string; color: string }[] = [
  { id: '', label: '默认（无色标）', color: '' },
  { id: 'prod', label: '生产环境 (Prod)', color: '#ef4444' },
  { id: 'staging', label: '预发环境 (Staging)', color: '#f59e0b' },
  { id: 'test', label: '测试环境 (Test)', color: '#3b82f6' },
  { id: 'dev', label: '开发环境 (Dev)', color: '#10b981' },
]
export const envMeta = (env?: HostEnv) => hostEnvs.find((e) => e.id === (env ?? '')) ?? hostEnvs[0]
export const validHexColor = (v: unknown): v is string =>
  typeof v === 'string' && /^#[0-9a-fA-F]{6}$/.test(v.trim())
export const normalizeColor = (v: unknown): string => (validHexColor(v) ? v.trim().toLowerCase() : '')
export const hostColors: { hex: string; label: string; env?: HostEnv }[] = [
  { hex: '#ef4444', label: '红色', env: 'prod' },
  { hex: '#f59e0b', label: '橙色', env: 'staging' },
  { hex: '#3b82f6', label: '蓝色', env: 'test' },
  { hex: '#10b981', label: '绿色', env: 'dev' },
  { hex: '#8b5cf6', label: '紫色' },
  { hex: '#ec4899', label: '粉色' },
  { hex: '#06b6d4', label: '青色' },
  { hex: '#64748b', label: '灰色' },
]
export const hostColor = (h?: Pick<Host, 'env' | 'color'>): string =>
  normalizeColor(h?.color) || envMeta(h?.env).color
export const hostColorLabel = (h?: Pick<Host, 'env' | 'color'>): string => {
  const c = hostColor(h)
  if (!c) return ''
  return hostColors.find((p) => p.hex === c)?.label || c.toUpperCase()
}
export type TunnelKind = 'local' | 'remote' | 'socks5'
export interface TunnelSpec {
  kind: TunnelKind
  localPort: number
  remotePort: number
  targetHost: string
  targetPort: number
}
export interface TunnelStatus {
  id: string
  kind: TunnelKind
  bindAddr: string
  target: string
  activeConns: number
  totalConns: number
  bytesTx: number
  bytesRx: number
}
export interface Host {
  host: string
  user: string
  port: number
  name: string
  protocol?: HostProtocol
  group?: string
  note?: string
  env?: HostEnv
  color?: string
  favorite?: boolean
  native?: boolean
  saved?: boolean
  local?: LocalShell
  identity?: string
  jump?: string
  x11?: boolean
  x11Display?: string
  forwardAgent?: boolean
  serialPort?: string
  baudRate?: number
  rdpFullscreen?: boolean
  forward?: { localPort: number; target: string; targetPort: number }
  tunnels?: TunnelSpec[]
}
export type Tab = Host & {
  id: string
  state: 'starting' | 'ready' | 'ended'
  cwd?: string
  tmuxSession?: string
  unread?: boolean
}
export type RemoteText = { id: string; path: string; name: string; line?: number }
export type SceneLayout = 'single' | 'split-h' | 'split-v' | 'grid'
export interface WorkspaceScene {
  id: string
  name: string
  hostKeys: string[]
  directories?: string[]
  ratio?: number
  visibleCount?: number
  layout: SceneLayout
  createdAt: number
}
export type Credentials = { pin: string; password: string; otp?: string }
export type Snippet = { name: string; command: string; group?: string; autoRun?: boolean }
export function extractTemplateVars(command: string): string[] {
  const vars: string[] = []
  const re = /\{\{\s*([a-zA-Z0-9_\-\u4e00-\u9fa5]{1,32})\s*\}\}/g
  let m: RegExpExecArray | null
  while ((m = re.exec(command)) !== null) {
    if (!vars.includes(m[1])) vars.push(m[1])
  }
  return vars
}
export function fillTemplateVars(command: string, values: Record<string, string>): string {
  return command.replace(/\{\{\s*([a-zA-Z0-9_\-\u4e00-\u9fa5]{1,32})\s*\}\}/g, (_, k: string) =>
    (values[k] ?? '').replace(/[\x00-\x1f\x7f]/g, ''),
  )
}
export interface ProbeResult {
  key: string
  online: boolean
  latencyMs?: number
  error?: string
}
export interface ConnectionTestResult {
  ok: boolean
  latencyMs: number
  authenticated: boolean
  fingerprint?: string
  message: string
}
export interface HostUsageRecord {
  count: number
  lastAt: number
  label: string
  endpoint: string
}
export interface ConnectionStats {
  total: number
  today: number
  weekTotal: number
  daily: { date: string; label: string; count: number }[]
  topHosts: {
    key: string
    label: string
    endpoint: string
    count: number
    lastAt: number
    host?: Host
  }[]
}
export type DockMode = '' | 'files' | 'metrics' | 'tunnels'
export type RightClickMode = 'menu' | 'paste-plain' | 'paste-raw'
export type ThemeMode = 'system' | 'light' | 'dark'
export type TerminalScheme = 'auto' | 'one-dark' | 'tokyo-night' | 'dracula' | 'solarized-light' | 'matrix'
export type Preferences = {
  themeMode: ThemeMode
  dark: boolean
  density: LayoutDensity
  terminalScheme: TerminalScheme
  uiFontSize: number
  terminalFontFamily: string
  fontSize: number
  lineHeight: number
  scrollback: number
  webglRenderer: boolean
  cursorStyle: 'block' | 'bar' | 'underline'
  blink: boolean
  closeAction: 'ask' | 'tray' | 'exit'
  confirmClose: boolean
  copyOnSelect: boolean
  rightClick: RightClickMode
  confirmMultilinePaste: boolean
  autoOpenDock: DockMode
  sftpFollowTerminal: boolean
  keywordHighlight: boolean
  highlightRules: HighlightRule[]
  autoTailLogs: boolean
  commandAssist: boolean
  autoReconnect: boolean
  keepaliveSec: number
  dangerGuard: 'prod' | 'all' | 'off'
  longCmdNotifySec: number
  autoLog: boolean
  logDir: string
  showQuickBar: boolean
  smartCopyPaste: boolean
  customShortcuts: Record<string, string>
}
export interface ShortcutDef {
  id: string
  label: string
  defaultKey: string
}
export const defaultShortcutDefs: ShortcutDef[] = [
  { id: 'palette', label: '命令面板', defaultKey: 'Ctrl+Shift+P' },
  { id: 'create', label: '新建连接', defaultKey: 'Ctrl+Shift+N' },
  { id: 'search', label: '搜索主机', defaultKey: 'Ctrl+Shift+F' },
  { id: 'find', label: '终端内查找', defaultKey: 'Ctrl+Shift+G' },
  { id: 'splitH', label: '左右分屏', defaultKey: 'Ctrl+Shift+D' },
  { id: 'splitV', label: '上下分屏', defaultKey: 'Ctrl+Shift+E' },
  { id: 'splitGrid', label: '四宫格分屏', defaultKey: 'Ctrl+Shift+4' },
  { id: 'sftp', label: '切换 SFTP 面板', defaultKey: 'Ctrl+Shift+S' },
  { id: 'metrics', label: '切换系统监控', defaultKey: 'Ctrl+Shift+M' },
  { id: 'sidebar', label: '收起或展开主机栏', defaultKey: 'Ctrl+Shift+B' },
  { id: 'lock', label: '离开工位一键锁屏', defaultKey: 'Ctrl+Shift+L' },
  { id: 'reconnect', label: '重新连接当前会话', defaultKey: 'Ctrl+Shift+R' },
  { id: 'close', label: '关闭当前终端', defaultKey: 'Ctrl+Shift+W' },
]
export function formatKeyEvent(e: KeyboardEvent): string {
  const parts: string[] = []
  if (e.ctrlKey) parts.push('Ctrl')
  if (e.altKey) parts.push('Alt')
  if (e.shiftKey) parts.push('Shift')
  let key = e.code
  if (key.startsWith('Key')) key = key.slice(3)
  else if (key.startsWith('Digit')) key = key.slice(5)
  else if (key === 'ArrowLeft') key = 'Left'
  else if (key === 'ArrowRight') key = 'Right'
  else if (key === 'ArrowUp') key = 'Up'
  else if (key === 'ArrowDown') key = 'Down'
  if (['ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'].includes(key))
    return ''
  parts.push(key)
  return parts.join('+')
}
export const defaultTerminalFont = 'Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace'
export const fontPresets = [
  { label: 'Cascadia Mono（Windows 推荐）', value: 'Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace' },
  { label: 'JetBrains Mono', value: '"JetBrains Mono", Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace' },
  { label: 'Fira Code', value: '"Fira Code", Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace' },
  { label: '更纱黑体 Sarasa Mono SC', value: '"Sarasa Mono SC", Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace' },
  { label: 'Consolas（经典清晰）', value: 'Consolas, "Microsoft YaHei UI", monospace' },
] as const
export const terminalSchemes = [
  { id: 'auto', label: '跟随应用主题' },
  { id: 'tokyo-night', label: 'Tokyo Night（深蓝夜色）' },
  { id: 'one-dark', label: 'One Dark（经典深灰）' },
  { id: 'dracula', label: 'Dracula（暗紫高对比）' },
  { id: 'matrix', label: '经典黑底绿字' },
  { id: 'solarized-light', label: 'Solarized Light（护眼浅色）' },
] as const
export const localShells: Host[] = (['powershell', 'cmd', 'wsl'] as const).map((local, i) => ({
  name: ['PowerShell', '命令提示符', 'WSL'][i],
  local,
  host: '',
  user: '',
  port: 0,
}))
export const builtins: Snippet[] = [
  { name: '磁盘空间', command: 'df -h', group: '巡检' },
  { name: '内存占用', command: 'free -h', group: '巡检' },
  { name: '系统负载', command: 'uptime', group: '巡检' },
  { name: '实时进程', command: 'top', group: '巡检' },
  { name: '网络监听端口', command: 'ss -tulpn', group: '网络' },
  { name: '查看服务状态', command: 'systemctl status {{service}}', group: '服务' },
  { name: '追踪服务日志', command: 'journalctl -xeu {{service}} -f', group: '日志' },
  { name: '系统版本', command: 'cat /etc/os-release', group: '巡检' },
]
export const label = (h: Host) =>
  h.name ||
  (h.protocol === 'serial'
    ? `${h.serialPort || h.host} (${h.baudRate || 115200})`
    : h.protocol === 'rdp'
      ? `RDP · ${h.host}`
      : h.user + '@' + h.host)
export const endpoint = (h: Host) =>
  h.local
    ? '本机 · ' + h.local
    : h.protocol === 'serial'
      ? `serial://${h.serialPort || h.host}@${h.baudRate || 115200}`
      : h.protocol === 'rdp'
        ? `rdp://${h.user ? h.user + '@' : ''}${h.host.includes(':') ? '[' + h.host + ']' : h.host}:${h.port || 3389}`
        : `${h.user}@${h.host.includes(':') ? '[' + h.host + ']' : h.host}:${h.port}`
export const key = (h: Host) => endpoint({ ...h, host: h.host.toLowerCase() })
export const vaulted = (h: Host) => !!h.native && (!h.protocol || h.protocol === 'ssh') && !h.identity && h.saved !== false
export const engine = (h: Host) =>
  h.local
    ? 'Windows ConPTY'
    : h.protocol === 'serial'
      ? '串口终端 (Serial)'
      : h.protocol === 'rdp'
        ? 'Windows RDP (mstsc)'
        : h.native
          ? h.x11
            ? '原生 SSH + X11'
            : '原生 SSH'
          : 'Windows OpenSSH'
export const initial = (): Host => ({ host: '', user: '', port: 22, name: '', native: true, saved: false })
const validPort = (p: unknown): p is number =>
  typeof p === 'number' && Number.isInteger(p) && p >= 1 && p <= 65535
function validHost(s: unknown): s is string {
  if (typeof s !== 'string' || !/^[a-zA-Z0-9_:][a-zA-Z0-9_.:\-]{0,252}$/.test(s)) return false
  if (s.includes(':')) {
    try {
      new URL('http://[' + s + ']/')
    } catch {
      return false
    }
  }
  return true
}
const validUser = (s: unknown) => typeof s === 'string' && /^[a-zA-Z0-9_.][a-zA-Z0-9_.\-]{0,127}$/.test(s)

// Strip ANSI escapes and collapse line breaks into spaces for safe single-line plain paste.
export function formatPlainPaste(text: string): string {
  return text
    .replace(/\x1b(?:\[[0-9;?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))/g, '')
    .replace(/[\r\n\t]+/g, ' ')
    .replace(/[\x00-\x1f\x7f]/g, '')
    .replace(/ {2,}/g, ' ')
    .trim()
}

// Extract remote working directory from standard Linux shell OSC 0/2 titles
// such as "root@server: /etc/nginx", "ubuntu@host:~/app", or "[root@host /var/log]".
// Only mirror text already echoed by the PTY, never locally captured keystrokes.
export function longPrompt(left: string, right: string, cols: number) {
  const prefix = left.match(/^(?:[^\s@/:]+@[^\s/:]+:[~\/].*?|\[[^\s@]+@[^\s\]]+ [~\/].*?\])[#$] /u)?.[0]
  if (!prefix) return
  // Approximate display cells for the visibility threshold only. Cursor offsets
  // always come from xterm, including when the path contains wide characters.
  const width = prefix.replace(/[^\x00-\xff]/gu, 'xx').length
  if (width < cols * 0.65 && cols - width >= Math.min(32, cols / 2)) return
  return { before: left.slice(prefix.length), after: right }
}

export function extractPromptPath(title: string): string | undefined {
  if (!title || title.length > 4096 || /[\x00-\x1f\x7f\\]/.test(title)) return
  const trimmed = title.trim()
  let candidate = ''
  const colonMatch = trimmed.match(/^[^\s@/:]+@[^\s/:]+:\s*(~(?:\/.*)?|\/.*)$/)
  if (colonMatch) {
    candidate = colonMatch[1].trim()
  } else {
    const bracketMatch = trimmed.match(/^\[[^\s@/:]+@[^\s\]]+\s+(~(?:\/[^\]]*)?|\/[^\]]*)\]$/)
    if (bracketMatch) candidate = bracketMatch[1].trim()
  }
  if (!candidate || new TextEncoder().encode(candidate).length > 4096) return
  if (candidate === '~' || candidate.startsWith('~/') || candidate.startsWith('/')) return candidate
  return undefined
}

// OSC 7 is an untrusted hint. Only pass its absolute path to the same session's
// SFTP browser. It must never be opened as a local URL or pasted into the shell.
export function reportedPath(value: string): string | undefined {
  if (value.length > 8192 || !/^file:\/\/[^/?#\\]*(\/[^?#\\]*)$/.test(value)) return
  try {
    const url = new URL(value)
    const path = decodeURIComponent(url.pathname)
    if (
      url.host.includes('@') ||
      !path.startsWith('/') ||
      /[\x00-\x1f\x7f\\]/.test(path) ||
      new TextEncoder().encode(path).length > 4096
    )
      return
    return path
  } catch {
    return
  }
}
const safeText = (v: unknown, max = 64) =>
  typeof v === 'string'
    ? v
        .replace(/[\u0000-\u001f\u007f]/g, '')
        .trim()
        .slice(0, max)
    : ''

// Parse a target, never a command line. IPv6 with a port must use brackets.
export function quickTarget(text: string): Host {
  const input = text.trim().replace(/^ssh(?:\s+|:\/\/)/i, '')
  const [a, b, ...extra] = input.split('@')
  const user = b === undefined ? '' : a,
    target = b === undefined ? a : b
  const match = target.match(/^\[([a-fA-F\d:.]+)\](?::(\d+))?$/) || target.match(/^([^:]+)(?::(\d+))?$/)
  const host = match?.[1] ?? target,
    port = Number(match?.[2] ?? 22)
  if (
    extra.length ||
    !validHost(host) ||
    (target.startsWith('[') && !host.includes(':')) ||
    !validPort(port) ||
    (b !== undefined && !validUser(user)) ||
    (!match && (!/^[a-fA-F\d:.]+$/.test(host) || host.split(':').length < 3))
  ) {
    throw Error('请使用 用户名@主机:端口 格式，IPv6 地址带端口时请加方括号。')
  }
  return { ...initial(), user, host, port }
}

// Only accept connection metadata. Imports cannot choose a private key, assume
// access to an existing Windows credential or implicitly enable a listener.
export function profile(value: unknown, trusted = false): Host | null {
  if (!value || typeof value !== 'object') return null
  const h = value as Host
  const proto: HostProtocol = h.protocol === 'rdp' || h.protocol === 'serial' ? h.protocol : 'ssh'
  const validEnv = (v: unknown): v is HostEnv =>
    v === '' || v === 'prod' || v === 'staging' || v === 'test' || v === 'dev'
  const cleanColor = normalizeColor(h.color)
  if (proto === 'serial') {
    const portName = safeText(h.serialPort || h.host, 32).toUpperCase()
    const baud = Number(h.baudRate || 115200)
    const comMatch = portName.match(/^COM(\d{1,3})$/)
    const comNum = comMatch ? Number(comMatch[1]) : 0
    if (!comMatch || comNum < 1 || comNum > 256 || !Number.isInteger(baud) || baud < 300 || baud > 4_000_000) return null
    return {
      host: portName,
      user: 'serial',
      port: 1,
      protocol: 'serial',
      serialPort: portName,
      baudRate: baud,
      name: safeText(h.name),
      group: safeText(h.group, 32),
      ...(safeText(h.note, 120) ? { note: safeText(h.note, 120) } : {}),
      ...(validEnv(h.env) && h.env ? { env: h.env } : {}),
      ...(cleanColor ? { color: cleanColor } : {}),
      favorite: h.favorite === true,
      native: false,
      saved: false,
    }
  }
  if (proto === 'rdp') {
    const port = Number(h.port || 3389)
    const user = safeText(h.user, 128)
    if (!validHost(h.host) || !validPort(port) || (user && !validUser(user))) return null
    return {
      host: h.host,
      user,
      port,
      protocol: 'rdp',
      rdpFullscreen: h.rdpFullscreen === true,
      name: safeText(h.name),
      group: safeText(h.group, 32),
      ...(safeText(h.note, 120) ? { note: safeText(h.note, 120) } : {}),
      ...(validEnv(h.env) && h.env ? { env: h.env } : {}),
      ...(cleanColor ? { color: cleanColor } : {}),
      favorite: h.favorite === true,
      native: false,
      saved: false,
    }
  }
  if (!validHost(h.host) || !validUser(h.user) || !validPort(h.port)) return null
  const native = h.native === true
  const out: Host = {
    host: h.host,
    user: h.user,
    port: h.port,
    name: safeText(h.name),
    group: safeText(h.group, 32),
    ...(safeText(h.note, 120) ? { note: safeText(h.note, 120) } : {}),
    ...(validEnv(h.env) && h.env ? { env: h.env } : {}),
    ...(cleanColor ? { color: cleanColor } : {}),
    favorite: h.favorite === true,
    native,
    saved: trusted && vaulted(h),
    ...(h.x11 === true ? { x11: true } : {}),
    ...(h.x11 === true && safeText(h.x11Display, 64) ? { x11Display: safeText(h.x11Display, 64) } : {}),
    ...(h.forwardAgent === true ? { forwardAgent: true } : {}),
  }
  if (trusted && h.identity) out.identity = safeText(h.identity, 1024)
  if (trusted) {
    const cleanJump = safeText(h.jump, 512)
    if (cleanJump) out.jump = cleanJump
    const f = h.forward
    if (f && validPort(f.localPort) && validPort(f.targetPort) && validHost(f.target)) {
      out.forward = { localPort: f.localPort, target: f.target, targetPort: f.targetPort }
    }
    if (Array.isArray(h.tunnels)) {
      const validTunnels: TunnelSpec[] = []
      for (const t of h.tunnels.slice(0, 16)) {
        if (!t || typeof t !== 'object') continue
        if (t.kind === 'local' && validPort(t.localPort) && validPort(t.targetPort) && validHost(t.targetHost)) {
          validTunnels.push({
            kind: 'local',
            localPort: t.localPort,
            remotePort: 0,
            targetHost: t.targetHost,
            targetPort: t.targetPort,
          })
        } else if (
          t.kind === 'remote' &&
          validPort(t.remotePort) &&
          validPort(t.targetPort) &&
          validHost(t.targetHost || '127.0.0.1')
        ) {
          validTunnels.push({
            kind: 'remote',
            localPort: 0,
            remotePort: t.remotePort,
            targetHost: t.targetHost || '127.0.0.1',
            targetPort: t.targetPort,
          })
        } else if (t.kind === 'socks5' && validPort(t.localPort)) {
          validTunnels.push({
            kind: 'socks5',
            localPort: t.localPort,
            remotePort: 0,
            targetHost: '',
            targetPort: 0,
          })
        }
      }
      if (validTunnels.length) out.tunnels = validTunnels
    }
  }
  return out
}

export type ImportFormat = 'novashell' | 'hexhub' | 'finalshell' | 'openssh' | 'mobaxterm' | 'xshell'

export interface ImportReport {
  format: ImportFormat
  formatLabel: string
  hosts: Host[]
  skippedNonSsh: number
  skippedInvalid: number
  hasEncryptedPasswords: boolean
}

function normalizeEnv(raw: unknown): HostEnv | undefined {
  if (typeof raw !== 'string') return undefined
  const v = raw.trim().toLowerCase()
  if (v === 'prod' || v === 'production' || v === '生产' || v === '生产环境') return 'prod'
  if (v === 'staging' || v === 'pre' || v === 'uat' || v === '预发' || v === '预发环境') return 'staging'
  if (v === 'test' || v === 'qa' || v === '测试' || v === '测试环境') return 'test'
  if (v === 'dev' || v === 'development' || v === '开发' || v === '开发环境') return 'dev'
  return undefined
}

function cleanDirPath(raw: unknown): string {
  if (typeof raw !== 'string') return ''
  const cleaned = raw
    .replace(/\\/g, '/')
    .replace(/^\/+|\/+$/g, '')
    .trim()
  return safeText(cleaned, 32)
}

function isNonSshProtocol(obj: Record<string, unknown>): boolean {
  const proto = String(obj.protocol ?? obj.type ?? obj.connType ?? obj.connectionType ?? '').trim().toLowerCase()
  if (
    ['rdp', 'windows', 'vnc', 'telnet', 'ftp', 'mysql', 'mariadb', 'postgres', 'postgresql', 'oracle', 'mssql', 'redis', 'mongodb', 'clickhouse', 'docker', 'k8s', 'kubernetes', 'serial'].includes(
      proto,
    )
  ) {
    return true
  }
  const numType = typeof obj.connection_type === 'number' ? obj.connection_type : typeof obj.connType === 'number' ? obj.connType : undefined
  // FinalShell: 1 = SSH, 2 = Windows RDP
  if (numType !== undefined && numType !== 1 && numType !== 0) return true
  if (obj.dbType || obj.database || obj.docker || obj.rdp) return true
  return false
}

function isFinalShellEntry(obj: Record<string, unknown>): boolean {
  return (
    'user_name' in obj ||
    'authentication_type' in obj ||
    'connection_type' in obj ||
    'folder_name' in obj ||
    'parent_id' in obj
  )
}

function parseHexHubRoot(root: Record<string, unknown>): ImportReport | null {
  const arr = Array.isArray(root.data) ? root.data : null
  if (!arr) return null
  const isHexHub =
    root.name === 'HexHub-Asset-Config' ||
    arr.some(
      (item) =>
        item &&
        typeof item === 'object' &&
        'data' in item &&
        item.data &&
        typeof (item as Record<string, unknown>).data === 'object' &&
        'host' in ((item as Record<string, unknown>).data as Record<string, unknown>),
    )
  if (!isHexHub) return null

  const rawHosts: unknown[] = []
  let skippedNonSsh = 0
  let skippedInvalid = 0
  let hasEncryptedPasswords = false

  for (const entry of arr) {
    if (!entry || typeof entry !== 'object') {
      skippedInvalid++
      continue
    }
    const item = entry as Record<string, unknown>
    const inner =
      item.data && typeof item.data === 'object' ? (item.data as Record<string, unknown>) : undefined
    // HexHub asset types: type === 2 is Linux SSH; skip folders, RDP, DB, Docker, etc.
    if (typeof item.type === 'number' && item.type !== 2) {
      skippedNonSsh++
      continue
    }
    if (!inner || isNonSshProtocol(inner)) {
      skippedNonSsh++
      continue
    }
    const hostStr = typeof inner.host === 'string' ? inner.host.trim() : ''
    const portNum = Number(inner.port ?? 22)
    const userStr = String(inner.user ?? inner.username ?? '').trim() || 'root'
    if (typeof inner.password === 'string' && inner.password.trim()) {
      hasEncryptedPasswords = true
    }
    const candidate = {
      host: hostStr,
      port: portNum,
      user: userStr,
      name: String(item.name ?? inner.name ?? hostStr).trim(),
      group: cleanDirPath(item.dirPath ?? item.group ?? ''),
      note: String(item.description ?? inner.description ?? '').trim(),
      env: normalizeEnv(inner.env ?? item.env),
      native: true,
    }
    const h = profile(candidate)
    if (h) rawHosts.push(h)
    else skippedInvalid++
  }

  const deduped = [...new Map((rawHosts as Host[]).map((h) => [key(h), h])).values()]
  return {
    format: 'hexhub',
    formatLabel: 'HexHub 导出配置',
    hosts: deduped,
    skippedNonSsh,
    skippedInvalid,
    hasEncryptedPasswords,
  }
}

function parseFinalShellRoot(parsedJson: unknown): ImportReport | null {
  const isSingleFs =
    !!parsedJson &&
    typeof parsedJson === 'object' &&
    !Array.isArray(parsedJson) &&
    isFinalShellEntry(parsedJson as Record<string, unknown>) &&
    'host' in (parsedJson as Record<string, unknown>)

  const rootObj =
    parsedJson && typeof parsedJson === 'object' && !Array.isArray(parsedJson)
      ? (parsedJson as Record<string, unknown>)
      : null

  const hasFsContainer =
    !!rootObj &&
    (Array.isArray(rootObj.conn_list) ||
      Array.isArray(rootObj.folder_list) ||
      Array.isArray(rootObj.node_list) ||
      Array.isArray(rootObj.connections) ||
      Array.isArray(rootObj.nodes) ||
      Array.isArray(rootObj.children))

  const isFsArray =
    Array.isArray(parsedJson) &&
    parsedJson.some(
      (item) =>
        item &&
        typeof item === 'object' &&
        (isFinalShellEntry(item as Record<string, unknown>) || Array.isArray((item as Record<string, unknown>).children)),
    )

  if (!isSingleFs && !hasFsContainer && !isFsArray) return null

  const folderMap = new Map<string, { name: string; parentId: string }>()
  const collectFolders = (list: unknown[]) => {
    for (const item of list) {
      if (!item || typeof item !== 'object') continue
      const r = item as Record<string, unknown>
      const id = String(r.id ?? r.folder_id ?? '').trim()
      const name = String(r.name ?? r.title ?? '').trim()
      const parentId = String(r.parent_id ?? r.parentId ?? '').trim()
      const isFolder =
        r.type === 'folder' ||
        r.type === 'dir' ||
        r.type === 0 ||
        r.is_folder === true ||
        (!('host' in r) && !!name)
      if (id && name && isFolder) {
        folderMap.set(id, { name, parentId })
      }
    }
  }

  const resolveFolderPath = (parentId: string): string => {
    const parts: string[] = []
    const visited = new Set<string>()
    let cur = parentId
    while (cur && cur !== '0' && cur !== 'root' && !visited.has(cur)) {
      visited.add(cur)
      const f = folderMap.get(cur)
      if (!f) break
      parts.unshift(f.name)
      cur = f.parentId
    }
    return cleanDirPath(parts.join('/'))
  }

  const rawHosts: Host[] = []
  let skippedNonSsh = 0
  let skippedInvalid = 0
  let hasEncryptedPasswords = false

  const visitNode = (node: unknown, groupTrail: string[]) => {
    if (!node || typeof node !== 'object') return
    const r = node as Record<string, unknown>
    const nodeName = String(r.name ?? r.title ?? '').trim()
    if (Array.isArray(r.children)) {
      const nextTrail = nodeName ? [...groupTrail, nodeName] : groupTrail
      for (const child of r.children) visitNode(child, nextTrail)
      return
    }
    const typeStr = String(r.type ?? '').trim().toLowerCase()
    if (typeStr === 'folder' || typeStr === 'dir' || r.is_folder === true || (r.type === 0 && !r.host)) {
      return
    }
    const hostVal = r.host ?? r.ip ?? r.address
    if (typeof hostVal !== 'string' || !hostVal.trim()) {
      if (r.type !== undefined) skippedNonSsh++
      return
    }
    if (isNonSshProtocol(r)) {
      skippedNonSsh++
      return
    }
    if (typeof r.password === 'string' && r.password.trim()) {
      hasEncryptedPasswords = true
    }
    const parentId = String(r.parent_id ?? r.parentId ?? '').trim()
    const groupFromParent = parentId ? resolveFolderPath(parentId) : ''
    const groupFromTrail = groupTrail.length ? cleanDirPath(groupTrail.join('/')) : ''
    const groupFromField = cleanDirPath(r.folder_name ?? r.group ?? r.dirPath ?? '')
    const candidate = {
      host: hostVal.trim(),
      port: Number(r.port ?? 22),
      user: String(r.user_name ?? r.username ?? r.user ?? '').trim() || 'root',
      name: nodeName || hostVal.trim(),
      group: groupFromParent || groupFromTrail || groupFromField,
      note: String(r.remark ?? r.description ?? r.note ?? '').trim(),
      env: normalizeEnv(r.env),
      native: true,
    }
    const h = profile(candidate)
    if (h) rawHosts.push(h)
    else skippedInvalid++
  }

  if (isSingleFs) {
    visitNode(parsedJson, [])
  } else if (Array.isArray(parsedJson)) {
    collectFolders(parsedJson)
    for (const item of parsedJson) visitNode(item, [])
  } else if (rootObj) {
    if (Array.isArray(rootObj.folder_list)) collectFolders(rootObj.folder_list)
    if (Array.isArray(rootObj.folders)) collectFolders(rootObj.folders)
    if (Array.isArray(rootObj.node_list)) collectFolders(rootObj.node_list)
    if (Array.isArray(rootObj.nodes)) collectFolders(rootObj.nodes)

    const connLists = [rootObj.conn_list, rootObj.connections, rootObj.node_list, rootObj.nodes, rootObj.children]
    for (const list of connLists) {
      if (Array.isArray(list)) {
        for (const item of list) visitNode(item, [])
      }
    }
  }

  const deduped = [...new Map(rawHosts.map((h) => [key(h), h])).values()]
  return {
    format: 'finalshell',
    formatLabel: 'FinalShell 导出配置',
    hosts: deduped,
    skippedNonSsh,
    skippedInvalid,
    hasEncryptedPasswords,
  }
}

function parseMobaXtermSessions(content: string): ImportReport | null {
  if (!/^\[Bookmarks(?:_\d+)?\]/m.test(content)) return null
  let currentGroup = ''
  const rawHosts: Host[] = []
  let skippedNonSsh = 0
  let skippedInvalid = 0
  for (const rawLine of content.split(/\r?\n/)) {
    const line = rawLine.trim()
    if (!line || line.startsWith(';') || line.startsWith('#')) continue
    if (line.startsWith('[') && line.endsWith(']')) {
      currentGroup = ''
      continue
    }
    const eq = line.indexOf('=')
    if (eq <= 0) continue
    const k = line.slice(0, eq).trim()
    const v = line.slice(eq + 1).trim()
    if (k === 'SubRep') {
      currentGroup = cleanDirPath(v)
      continue
    }
    if (k === 'ImgNum') continue
    // Format: Name=#icon#type%host%port%user%... (type 0 = SSH)
    const m = /^#\d+#(\d+)%([^%]*)%([^%]*)%([^%]*)/.exec(v)
    if (!m) continue
    const sessType = Number(m[1])
    if (sessType !== 0) {
      skippedNonSsh++
      continue
    }
    const hostVal = m[2].trim()
    const portVal = Number(m[3].trim() || 22)
    const userVal = m[4].trim() || 'root'
    const h = profile({
      name: k,
      host: hostVal,
      port: portVal,
      user: userVal,
      group: currentGroup || 'MobaXterm',
      native: true,
    })
    if (h) rawHosts.push(h)
    else skippedInvalid++
  }
  return {
    format: 'mobaxterm',
    formatLabel: 'MobaXterm 书签 (.mxtsessions)',
    hosts: [...new Map(rawHosts.map((h) => [key(h), h])).values()],
    skippedNonSsh,
    skippedInvalid,
    hasEncryptedPasswords: false,
  }
}

function parseXshellSession(content: string): ImportReport | null {
  if (!/^\[CONNECTION\]/im.test(content)) return null
  let section = ''
  let hostVal = ''
  let portVal = 22
  let userVal = ''
  let protoVal = 'SSH'
  let descVal = ''
  let hasPwd = false
  for (const rawLine of content.split(/\r?\n/)) {
    const line = rawLine.trim()
    if (!line || line.startsWith(';') || line.startsWith('#')) continue
    if (line.startsWith('[') && line.endsWith(']')) {
      section = line.slice(1, -1).trim().toUpperCase()
      continue
    }
    const eq = line.indexOf('=')
    if (eq <= 0) continue
    const k = line.slice(0, eq).trim().toLowerCase()
    const v = line.slice(eq + 1).trim()
    if (section === 'CONNECTION') {
      if (k === 'host') hostVal = v
      else if (k === 'port' && Number(v)) portVal = Number(v)
      else if (k === 'protocol') protoVal = v.toUpperCase()
    } else if (section === 'CONNECTION:AUTHENTICATION') {
      if (k === 'username') userVal = v
      else if (k === 'password' && v) hasPwd = true
    } else if (section === 'SESSIONINFO') {
      if (k === 'description') descVal = v
    }
  }
  if (protoVal && protoVal !== 'SSH') {
    return {
      format: 'xshell',
      formatLabel: 'Xshell 会话 (.xsh)',
      hosts: [],
      skippedNonSsh: 1,
      skippedInvalid: 0,
      hasEncryptedPasswords: hasPwd,
    }
  }
  const h = profile({
    name: hostVal,
    host: hostVal,
    port: portVal,
    user: userVal || 'root',
    group: 'Xshell',
    note: descVal,
    native: true,
  })
  return {
    format: 'xshell',
    formatLabel: 'Xshell 会话 (.xsh)',
    hosts: h ? [h] : [],
    skippedNonSsh: 0,
    skippedInvalid: h ? 0 : 1,
    hasEncryptedPasswords: hasPwd,
  }
}

export function importHostsDetailed(text: string, trustedLocal = false): ImportReport {
  const content = text.trim()
  if (!content) {
    return {
      format: 'novashell',
      formatLabel: '空白文件',
      hosts: [],
      skippedNonSsh: 0,
      skippedInvalid: 0,
      hasEncryptedPasswords: false,
    }
  }

  // Check INI-based session files ([Bookmarks] / [CONNECTION]) before JSON array check ('[')
  const moba = parseMobaXtermSessions(content)
  if (moba) return moba

  const xsh = parseXshellSession(content)
  if (xsh) return xsh

  if (content.startsWith('{') || content.startsWith('[')) {
    const parsedJson: unknown = JSON.parse(content)

    if (parsedJson && typeof parsedJson === 'object' && !Array.isArray(parsedJson)) {
      const hex = parseHexHubRoot(parsedJson as Record<string, unknown>)
      if (hex) return hex
    }

    const fsReport = parseFinalShellRoot(parsedJson)
    if (fsReport) return fsReport

    // Standard NovaShell JSON array or { hosts: [...] }
    const items = Array.isArray(parsedJson)
      ? parsedJson
      : parsedJson && typeof parsedJson === 'object' && Array.isArray((parsedJson as Record<string, unknown>).hosts)
        ? ((parsedJson as Record<string, unknown>).hosts as unknown[])
        : []
    let skippedInvalid = 0
    const valid: Host[] = []
    for (const item of items) {
      const h = profile(item)
      if (h) valid.push(h)
      else skippedInvalid++
    }
    return {
      format: 'novashell',
      formatLabel: 'NovaShell JSON 配置',
      hosts: [...new Map(valid.map((h) => [key(h), h])).values()],
      skippedNonSsh: 0,
      skippedInvalid,
      hasEncryptedPasswords: false,
    }
  }

  // OpenSSH config: explicit Host blocks only. Never interpret ProxyCommand, Match, Include or LocalCommand.
  const parsed: unknown[] = []
  let names: string[] = []
  let fields: Record<string, string> = {}
  const flush = () =>
    names.forEach((name) =>
      parsed.push({
        name,
        group: 'OpenSSH',
        host: fields.hostname || name,
        port: Number(fields.port || 22),
        user: fields.user,
        ...(trustedLocal && fields.proxyjump ? { jump: fields.proxyjump } : {}),
        ...(trustedLocal && fields.forwardagent?.toLowerCase() === 'yes' ? { forwardAgent: true } : {}),
        native: trustedLocal,
      }),
    )
  for (const line of content.split(/\r?\n/)) {
    const [first, ...values] = line
      .split('#')[0]
      .trim()
      .split(/[\s=]+/)
    const directive = first.toLowerCase()
    if (directive === 'host' || directive === 'match') {
      flush()
      names = directive === 'host' ? values.filter((name) => validHost(name)) : []
      fields = {}
    } else if (
      ['hostname', 'user', 'port', ...(trustedLocal ? ['proxyjump', 'forwardagent'] : [])].includes(directive) &&
      values.length === 1
    ) {
      fields[directive] ??= values[0]
    }
  }
  flush()
  const valid = parsed.map((item) => profile(item, trustedLocal)).filter((h): h is Host => !!h)
  return {
    format: 'openssh',
    formatLabel: 'OpenSSH Config',
    hosts: [...new Map(valid.map((h) => [key(h), h])).values()],
    skippedNonSsh: 0,
    skippedInvalid: parsed.length - valid.length,
    hasEncryptedPasswords: false,
  }
}

export function importHosts(text: string): Host[] {
  return importHostsDetailed(text).hosts
}

export function exportHexHubJson(hosts: Host[]): string {
  const now = `Date(${Date.now()})`
  const data = hosts
    .filter((h) => !h.local)
    .map((h) => ({
      id: typeof crypto !== 'undefined' && 'randomUUID' in crypto ? crypto.randomUUID() : key(h),
      type: 2,
      dirPath: h.group ? `/${h.group.replace(/^\/+|\/+$/g, '')}` : '/',
      name: h.name || h.host,
      description: h.note ?? '',
      data: {
        host: h.host,
        port: h.port,
        user: h.user,
        authType: 0,
        password: '',
        env: h.env ?? '',
        name: h.name || h.host,
        charset: 'UTF-8',
        terminalType: 'xterm-256color',
        enableSftp: true,
        description: h.note ?? '',
        tunnels: [],
      },
      updated: now,
      created: now,
    }))
  return JSON.stringify(
    {
      name: 'HexHub-Asset-Config',
      version: 4,
      time: now,
      data,
    },
    null,
    2,
  )
}
