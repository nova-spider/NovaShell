<script setup lang="ts">
import { computed, shallowRef } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { Download, FileUp, FolderOpen, Info, RefreshCw, ShieldCheck, Upload, Users } from 'lucide-vue-next'
import { decryptBackup, encryptBackup } from './crypto'
import {
  endpoint,
  hostColor,
  hostColorLabel,
  exportHexHubJson,
  importHostsDetailed,
  key,
  label,
  profile,
  type Host,
  type Snippet,
} from './model'
import Modal from './Modal.vue'

const hosts = defineModel<Host[]>({ required: true })
const props = defineProps<{ snippets?: Snippet[]; groupNames?: string[] }>()
const emit = defineEmits<{
  close: []
  notify: [text: string]
  addGroups: [groups: string[]]
  restoreBundle: [bundle: { hosts: Host[]; snippets?: Snippet[]; groups?: string[] }]
}>()

const tab = shallowRef<'plain' | 'encrypted' | 'team'>('plain')
interface TeamWorkspaceFile {
  version: number
  teamName: string
  updatedBy: string
  updatedAt: number
  hosts: Host[]
  groups: string[]
  snippets: Snippet[]
}
const teamPath = shallowRef((() => {
  try { return localStorage.getItem('teamWorkspacePath') ?? '' } catch { return '' }
})())
const teamName = shallowRef((() => {
  try { return localStorage.getItem('teamWorkspaceName') ?? '默认运维团队' } catch { return '默认运维团队' }
})())
const teamAuthor = shallowRef((() => {
  try { return localStorage.getItem('teamWorkspaceAuthor') ?? '' } catch { return '' }
})())
const teamRemote = shallowRef<TeamWorkspaceFile | null>(null)
const teamStatus = shallowRef('')
const teamSecret = shallowRef('')
const teamEncrypted = shallowRef(false)
const teamNeedSecret = shallowRef(false)

function isEncryptedEnvelope(raw: string): boolean {
  try {
    const obj = JSON.parse(raw) as Record<string, unknown>
    return obj?.format === 'NOVASHELL-BACKUP-V1' && typeof obj.data === 'string'
  } catch {
    return false
  }
}

async function decodeTeamRaw(raw: string): Promise<TeamWorkspaceFile> {
  let parsed: Partial<TeamWorkspaceFile>
  if (isEncryptedEnvelope(raw)) {
    teamEncrypted.value = true
    if (!teamSecret.value.trim()) {
      teamNeedSecret.value = true
      throw Error('该团队工作区已加密，请输入团队共享密钥后再读取')
    }
    parsed = await decryptBackup<Partial<TeamWorkspaceFile>>(raw, teamSecret.value.trim())
    teamNeedSecret.value = false
  } else {
    teamEncrypted.value = false
    teamNeedSecret.value = false
    parsed = JSON.parse(raw) as Partial<TeamWorkspaceFile>
  }
  const validHosts = (Array.isArray(parsed.hosts) ? parsed.hosts : [])
    .map((h) => profile(h, false))
    .filter((h): h is Host => !!h)
  return {
    version: Number(parsed.version) || 1,
    teamName: String(parsed.teamName || '团队工作区').slice(0, 48),
    updatedBy: String(parsed.updatedBy || '未知成员').slice(0, 48),
    updatedAt: Number(parsed.updatedAt) || Date.now(),
    hosts: validHosts,
    groups: Array.isArray(parsed.groups) ? parsed.groups.filter((g): g is string => typeof g === 'string') : [],
    snippets: Array.isArray(parsed.snippets)
      ? parsed.snippets.filter((s): s is Snippet => !!s && typeof s.name === 'string' && typeof s.command === 'string')
      : [],
  }
}

function mergeTeamPayload(remote: TeamWorkspaceFile | null, localHosts: Host[], localGroups: string[], localSnippets: Snippet[]) {
  const hostMap = new Map<string, Host>()
  if (remote) {
    for (const h of remote.hosts) hostMap.set(key(h), h)
  }
  for (const h of localHosts) {
    const clean = profile(h, false)
    if (!clean) continue
    const k = key(clean)
    const prev = hostMap.get(k)
    hostMap.set(
      k,
      prev
        ? {
            ...prev,
            ...clean,
            note: clean.note || prev.note,
            group: clean.group || prev.group,
            env: clean.env || prev.env,
          }
        : clean,
    )
  }
  const groups = [...new Set([...(remote?.groups ?? []), ...localGroups])]
  const snipMap = new Map<string, Snippet>()
  for (const s of remote?.snippets ?? []) snipMap.set(`${s.group ?? ''}::${s.name}`, s)
  for (const s of localSnippets) snipMap.set(`${s.group ?? ''}::${s.name}`, s)
  return {
    hosts: [...hostMap.values()],
    groups,
    snippets: [...snipMap.values()],
  }
}

function saveTeamPrefs() {
  try {
    localStorage.setItem('teamWorkspacePath', teamPath.value)
    localStorage.setItem('teamWorkspaceName', teamName.value)
    localStorage.setItem('teamWorkspaceAuthor', teamAuthor.value)
  } catch {}
}

async function pickTeamFolder() {
  if (!isTauri()) return
  try {
    const chosen = await invoke<string | null>('team_pick_workspace')
    if (chosen) {
      teamPath.value = chosen
      saveTeamPrefs()
      await inspectTeamWorkspace()
    }
  } catch (e) {
    error.value = String(e)
  }
}

async function inspectTeamWorkspace() {
  if (!teamPath.value || !isTauri()) return
  loading.value = true
  error.value = ''
  teamStatus.value = ''
  try {
    const raw = await invoke<string | null>('team_read_workspace', { path: teamPath.value })
    if (!raw) {
      teamRemote.value = null
      teamStatus.value = '该目录尚未初始化团队工作区，点击「推送到团队」即可创建。'
      return
    }
    const parsed = await decodeTeamRaw(raw)
    teamRemote.value = parsed
    if (teamRemote.value.teamName) teamName.value = teamRemote.value.teamName
    saveTeamPrefs()
  } catch (e) {
    error.value = '读取团队工作区失败：' + String(e)
  } finally {
    loading.value = false
  }
}

async function pushTeamWorkspace() {
  if (!teamPath.value || !isTauri() || loading.value) return
  if (teamSecret.value.trim() && teamSecret.value.trim().length < 4) {
    error.value = '团队共享密钥至少需要 4 位字符'
    return
  }
  loading.value = true
  error.value = ''
  saveTeamPrefs()
  try {
    // Re-read latest disk copy before pushing so teammates' additions are merged rather than overwritten.
    let latestRemote: TeamWorkspaceFile | null = teamRemote.value
    let mergedConflict = false
    const diskRaw = await invoke<string | null>('team_read_workspace', { path: teamPath.value })
    if (diskRaw) {
      const diskParsed = await decodeTeamRaw(diskRaw)
      if (!teamRemote.value || diskParsed.version > teamRemote.value.version) {
        mergedConflict = !!teamRemote.value && diskParsed.version > teamRemote.value.version
        latestRemote = diskParsed
      }
    }
    const merged = mergeTeamPayload(
      latestRemote,
      hosts.value,
      props.groupNames ?? [],
      props.snippets ?? [],
    )
    const payload: TeamWorkspaceFile = {
      version: (latestRemote?.version ?? 0) + 1,
      teamName: teamName.value.trim() || '默认运维团队',
      updatedBy: teamAuthor.value.trim() || '成员',
      updatedAt: Date.now(),
      hosts: merged.hosts,
      groups: merged.groups,
      snippets: merged.snippets,
    }
    const secret = teamSecret.value.trim()
    const serialized = secret ? await encryptBackup(payload, secret) : JSON.stringify(payload, null, 2)
    await invoke('team_write_workspace', { path: teamPath.value, json: serialized })
    teamRemote.value = payload
    teamEncrypted.value = !!secret
    const conflictNote = mergedConflict ? '（已自动合并他人的最新提交，无覆盖丢失）' : ''
    const encNote = secret ? ' · AES-256-GCM 加密' : ''
    teamStatus.value = `已发布团队版本 v${payload.version}${encNote}（${payload.hosts.length} 台主机 · ${payload.snippets.length} 条命令）${conflictNote}`
    emit('notify', `团队工作区已同步至 v${payload.version}`)
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function importLocalSshConfig() {
  if (!isTauri() || loading.value) return
  loading.value = true
  error.value = ''
  try {
    const raw = await invoke<string | null>('read_ssh_config')
    if (!raw || !raw.trim()) {
      error.value = '未找到本机 ~/.ssh/config 文件或文件内容为空。'
      return
    }
    const report = importHostsDetailed(raw, true)
    imported.value = report.hosts
    detectedFormats.value = [report.formatLabel]
    skippedNonSsh.value = report.skippedNonSsh
    hasEncryptedPwd.value = false
    if (!report.hosts.length) {
      error.value = '~/.ssh/config 中未解析到可用的 Host 节点。'
    }
  } catch (e) {
    error.value = '读取 ~/.ssh/config 失败：' + String(e)
  } finally {
    loading.value = false
  }
}

function pullTeamWorkspace() {
  if (!teamRemote.value) return
  emit('restoreBundle', {
    hosts: teamRemote.value.hosts,
    groups: teamRemote.value.groups,
    snippets: teamRemote.value.snippets,
  })
  emit('notify', `已从团队「${teamRemote.value.teamName}」合并 v${teamRemote.value.version} 配置`)
  emit('close')
}
const imported = shallowRef<Host[]>([])
const detectedFormats = shallowRef<string[]>([])
const skippedNonSsh = shallowRef(0)
const hasEncryptedPwd = shallowRef(false)
const overwriteExisting = shallowRef(false)
const dragging = shallowRef(false)
const error = shallowRef('')
const loading = shallowRef(false)
const encPassword = shallowRef('')
const decPassword = shallowRef('')
const encFileText = shallowRef('')
const encFileName = shallowRef('')

const existingKeys = computed(() => new Set(hosts.value.map(key)))
const fresh = computed(() => imported.value.filter((h) => !existingKeys.value.has(key(h))))
const duplicates = computed(() => imported.value.length - fresh.value.length)
const applyCount = computed(() => (overwriteExisting.value ? imported.value.length : fresh.value.length))

async function parseFiles(files: FileList | File[]) {
  const list = Array.from(files)
  if (!list.length) return
  imported.value = []
  detectedFormats.value = []
  skippedNonSsh.value = 0
  hasEncryptedPwd.value = false
  error.value = ''
  try {
    const merged = new Map<string, Host>()
    const formats = new Set<string>()
    let nonSsh = 0
    let encPwd = false
    for (const file of list) {
      if (file.size > 4 * 1024 * 1024) throw Error(`文件「${file.name}」超过 4 MB 上限。`)
      const report = importHostsDetailed(await file.text())
      if (report.hosts.length || report.skippedNonSsh) formats.add(report.formatLabel)
      nonSsh += report.skippedNonSsh
      if (report.hasEncryptedPasswords) encPwd = true
      for (const h of report.hosts) merged.set(key(h), h)
    }
    imported.value = [...merged.values()]
    detectedFormats.value = [...formats]
    skippedNonSsh.value = nonSsh
    hasEncryptedPwd.value = encPwd
    if (!imported.value.length) {
      error.value = nonSsh
        ? `已跳过 ${nonSsh} 条非 Linux SSH 记录，未找到可导入的 Linux SSH 主机。`
        : '未识别到有效的 Linux SSH 主机，请确认文件为 HexHub / FinalShell / NovaShell JSON 或 OpenSSH Config。'
    }
  } catch (e) {
    error.value = '解析失败：' + String(e)
  }
}

function read(e: Event) {
  const input = e.target as HTMLInputElement
  const files = input.files
  if (files?.length) void parseFiles(files)
  input.value = ''
}

function onDrop(e: DragEvent) {
  dragging.value = false
  const files = e.dataTransfer?.files
  if (files?.length) void parseFiles(files)
}

function apply() {
  const incoming = overwriteExisting.value ? imported.value : fresh.value
  if (!incoming.length) return
  const map = new Map(hosts.value.map((h) => [key(h), h]))
  let added = 0
  let updated = 0
  for (const h of incoming) {
    const k = key(h)
    const prev = map.get(k)
    if (prev) {
      map.set(k, {
        ...prev,
        name: h.name || prev.name,
        group: h.group || prev.group,
        note: h.note || prev.note,
        env: h.env || prev.env,
        color: h.color || prev.color,
        native: true,
      })
      updated++
    } else {
      map.set(k, h)
      added++
    }
  }
  hosts.value = [...map.values()]
  const newGroups = [...new Set(incoming.map((h) => h.group).filter((g): g is string => !!g))]
  if (newGroups.length) emit('addGroups', newGroups)
  const msg = updated
    ? `已新增 ${added} 台、更新 ${updated} 台 Linux 主机`
    : `已成功导入 ${added} 台 Linux 主机`
  emit('notify', msg)
  emit('close')
}

async function backupNova() {
  loading.value = true
  error.value = ''
  try {
    const data = JSON.stringify(
      hosts.value.map((h) => profile(h)).filter(Boolean),
      null,
      2,
    )
    if (await invoke<boolean>('export_text', { kind: 'hosts', data })) {
      emit('notify', '已导出 NovaShell 标准 JSON')
    }
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function backupHexHub() {
  loading.value = true
  error.value = ''
  try {
    const data = exportHexHubJson(hosts.value)
    if (await invoke<boolean>('export_text', { kind: 'hosts', data })) {
      emit('notify', '已导出 HexHub 兼容 JSON 配置')
    }
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function exportEncrypted() {
  if (loading.value) return
  error.value = ''
  loading.value = true
  try {
    const payload = {
      hosts: hosts.value.map((h) => profile(h, true)).filter(Boolean),
      groups: props.groupNames ?? [],
      snippets: props.snippets ?? [],
    }
    const encrypted = await encryptBackup(payload, encPassword.value)
    encPassword.value = ''
    if (await invoke<boolean>('export_text', { kind: 'hosts', data: encrypted })) {
      emit('notify', '已导出 AES-256-GCM 加密迁移包')
    }
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function readEncryptedFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  error.value = ''
  if (file.size > 4 * 1024 * 1024) {
    error.value = '加密备份文件不能超过 4 MB'
    return
  }
  encFileText.value = await file.text()
  encFileName.value = file.name
}

async function restoreEncrypted() {
  if (!encFileText.value || !decPassword.value || loading.value) return
  error.value = ''
  loading.value = true
  try {
    const bundle = await decryptBackup<{ hosts?: unknown[]; groups?: string[]; snippets?: Snippet[] }>(
      encFileText.value,
      decPassword.value,
    )
    const validHosts = (Array.isArray(bundle.hosts) ? bundle.hosts : [])
      .map((h) => profile(h, false))
      .filter((h): h is Host => !!h)
    emit('restoreBundle', {
      hosts: validHosts,
      groups: Array.isArray(bundle.groups) ? bundle.groups : undefined,
      snippets: Array.isArray(bundle.snippets) ? bundle.snippets : undefined,
    })
    decPassword.value = ''
    encFileText.value = ''
    emit('close')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}
</script>
<template>
  <Modal class="library-modal" title="导入与导出 / 配置迁移" @close="emit('close')" :busy="loading">
    <div class="mode-tabs mode-tabs-3" role="tablist">
      <button type="button" role="tab" :aria-selected="tab === 'plain'" @click="tab = 'plain'; error = ''">
        通用导入导出
      </button>
      <button type="button" role="tab" :aria-selected="tab === 'encrypted'" @click="tab = 'encrypted'; error = ''">
        <ShieldCheck :size="14" />加密迁移包
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'team'"
        @click="tab = 'team'; error = ''; if (teamPath && !teamRemote) void inspectTeamWorkspace()"
      >
        <Users :size="14" />团队协作
      </button>
    </div>

    <template v-if="tab === 'plain'">
      <div class="stack">
        <div class="format-badges row">
          <span class="fmt-pill">~/.ssh/config</span>
          <span class="fmt-pill">MobaXterm .mxtsessions</span>
          <span class="fmt-pill">Xshell .xsh</span>
          <span class="fmt-pill">FinalShell</span>
          <span class="fmt-pill">HexHub</span>
          <span class="fmt-pill">NovaShell JSON</span>
        </div>
        <div class="between">
          <p class="desc">
            自动识别导入格式，支持多选拖入或一键读取本机 <code>~/.ssh/config</code>（自动解析私钥路径、跳板机与 Agent 转发）。
          </p>
          <button
            v-if="isTauri()"
            type="button"
            class="secondary"
            style="flex-shrink: 0"
            :disabled="loading"
            @click="importLocalSshConfig"
          >
            <FolderOpen :size="14" />读取 ~/.ssh/config
          </button>
        </div>

        <label
          class="dropzone"
          :class="{ dragging }"
          @dragover.prevent="dragging = true"
          @dragleave.prevent="dragging = false"
          @drop.prevent="onDrop"
        >
          <Upload :size="18" />
          <span>点击选择文件，或将 JSON / .mxtsessions / .xsh / OpenSSH 配置拖放到此处</span>
          <small>支持多选（例如批量选中多个 Xshell .xsh 或 FinalShell *_connect_config.json）</small>
          <input aria-label="选择主机文件" type="file" multiple accept=".json,.txt,.conf,.xsh,.mxtsessions,*" @change="read" />
        </label>

        <template v-if="imported.length">
          <div class="summary-bar between">
            <div class="row">
              <span v-for="fmt in detectedFormats" :key="fmt" class="detected-tag">{{ fmt }}</span>
              <span>
                共识别 <strong>{{ imported.length }}</strong> 台（新增 {{ fresh.length }}，已存在 {{ duplicates }}<template v-if="skippedNonSsh">，已过滤非 SSH {{ skippedNonSsh }} 条</template>）
              </span>
            </div>
          </div>

          <label v-if="duplicates > 0" class="check">
            <input type="checkbox" v-model="overwriteExisting" />覆盖更新已有同地址主机的名称、分组、备注与颜色标记
          </label>

          <div v-if="hasEncryptedPwd" class="pwd-hint row">
            <Info :size="15" />
            <span>原配置含工具专属加密密码，出于安全不迁移密文；导入后首次连接输入密码并勾选记住，即可自动免密直连。</span>
          </div>

          <div v-if="applyCount" class="preview">
            <div
              class="preview-row"
              v-for="h in (overwriteExisting ? imported : fresh).slice(0, 100)"
              :key="key(h)"
            >
              <i
                v-if="hostColor(h)"
                class="env-dot"
                :style="{ background: hostColor(h) }"
                :title="hostColorLabel(h)"
              />
              <span class="clip prev-name">{{ label(h) }}</span>
              <span v-if="h.group" class="prev-group clip">{{ h.group }}</span>
              <span v-if="h.note" class="prev-note clip" :title="h.note">{{ h.note }}</span>
              <code class="prev-addr">{{ endpoint(h) }}</code>
            </div>
            <p v-if="applyCount > 100" class="more-tip">仅预览前 100 台，点击下方按钮将全部导入</p>
          </div>
          <button class="primary" :disabled="!applyCount" @click="apply">
            <FileUp />导入 {{ applyCount }} 台 Linux 主机
          </button>
        </template>
      </div>
      <div class="divider" />
      <p class="desc">导出主机地址、用户名、分组、颜色标记、备注与收藏（密码、私钥路径与跳板配置绝不以明文导出）。</p>
      <div class="actions export-actions">
        <button class="secondary" :disabled="!hosts.length || loading" @click="backupNova">
          <Download />导出 NovaShell JSON ({{ hosts.length }})
        </button>
        <button class="secondary" :disabled="!hosts.length || loading" @click="backupHexHub">
          <Download />导出 HexHub 兼容 JSON
        </button>
      </div>
    </template>

    <template v-else-if="tab === 'encrypted'">
      <div class="stack">
        <p class="desc">
          使用 <strong>PBKDF2-SHA256 + AES-256-GCM</strong> 打包加密导出全部主机、分组与快捷命令，方便换电脑快速恢复（Windows
          凭据库密码不会离开本机）。
        </p>
        <form class="row" @submit.prevent="exportEncrypted">
          <input
            v-model="encPassword"
            type="password"
            autocomplete="new-password"
            placeholder="设置备份密码（至少 4 位）"
            aria-label="设置备份密码"
            :disabled="loading"
          />
          <button class="primary" :disabled="loading || encPassword.length < 4">
            <Download :size="15" />加密导出
          </button>
        </form>
      </div>
      <div class="divider" />
      <div class="stack">
        <p class="desc">从加密迁移包恢复主机、分组与快捷命令：</p>
        <input aria-label="选择加密备份文件" type="file" @change="readEncryptedFile" />
        <small v-if="encFileName">已选择：{{ encFileName }}</small>
        <form v-if="encFileText" class="row" @submit.prevent="restoreEncrypted">
          <input
            v-model="decPassword"
            type="password"
            autocomplete="current-password"
            placeholder="输入备份解密密码"
            aria-label="输入备份解密密码"
            :disabled="loading"
          />
          <button class="primary" :disabled="loading || !decPassword">
            <FileUp :size="15" />解密并恢复
          </button>
        </form>
      </div>
    </template>

    <template v-else>
      <div class="stack">
        <p class="desc">
          指向任意 <strong>Git 仓库 / OneDrive / NAS 共享目录</strong>，团队成员可双向共享主机资产、分组、环境色标与快捷命令库；所有个人密码与私钥路径自动剥离，确保零凭据泄露。
        </p>
        <div class="row">
          <input
            v-model.trim="teamPath"
            placeholder="选择团队共享工作区路径（自动生成 novashell-team-workspace.json）"
            readonly
          />
          <button type="button" class="secondary" :disabled="loading" @click="pickTeamFolder">
            <FolderOpen :size="14" />选择目录
          </button>
          <button
            v-if="teamPath"
            type="button"
            class="icon"
            title="刷新读取团队工作区"
            :disabled="loading"
            @click="inspectTeamWorkspace"
          >
            <RefreshCw :size="14" />
          </button>
        </div>
        <div class="team-meta-inputs">
          <label class="field">
            <span>团队名称</span>
            <input v-model.trim="teamName" maxlength="48" placeholder="如：基础架构 SRE 组" @blur="saveTeamPrefs" />
          </label>
          <label class="field">
            <span>我的署名（写入同步审计）</span>
            <input v-model.trim="teamAuthor" maxlength="48" placeholder="如：Alice" @blur="saveTeamPrefs" />
          </label>
        </div>
        <label class="field">
          <span>团队共享加密密钥（可选，≥4位即启用 AES-256-GCM 加密同步）</span>
          <div class="row">
            <input
              v-model="teamSecret"
              type="password"
              autocomplete="off"
              :placeholder="teamNeedSecret ? '检测到加密工作区，请输入共享密钥后点击刷新' : '留空则以明文 JSON 同步（不含个人密码）'"
            />
            <button
              v-if="teamNeedSecret && teamPath"
              type="button"
              class="secondary"
              :disabled="loading || !teamSecret"
              @click="inspectTeamWorkspace"
            >
              解锁读取
            </button>
          </div>
        </label>
        <div v-if="teamRemote" class="team-card">
          <div class="between">
            <strong>{{ teamRemote.teamName }} · v{{ teamRemote.version }} <span v-if="teamEncrypted" class="detected-tag">AES-256-GCM</span></strong>
            <small class="muted">{{ teamRemote.updatedBy }} · {{ new Date(teamRemote.updatedAt).toLocaleString('zh-CN', { hour12: false }) }}</small>
          </div>
          <small class="muted">
            包含 {{ teamRemote.hosts.length }} 台主机 · {{ teamRemote.groups.length }} 个分组 · {{ teamRemote.snippets.length }} 条团队快捷命令
          </small>
        </div>
        <small v-if="teamStatus" class="team-ok">{{ teamStatus }}</small>
        <div class="actions">
          <button type="button" class="secondary" :disabled="loading || !teamPath" @click="pushTeamWorkspace">
            <Upload :size="14" />推送本地到团队
          </button>
          <button type="button" class="primary" :disabled="loading || !teamRemote" @click="pullTeamWorkspace">
            <Download :size="14" />拉取并安全合并
          </button>
        </div>
      </div>
    </template>

    <p class="error" v-if="error" role="alert">{{ error }}</p>
  </Modal>
</template>
<style scoped>
.library-modal {
  width: min(560px, 94vw);
}
.mode-tabs {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 4px;
  padding: 4px;
  border-radius: 9px;
  background: var(--page);
  margin-bottom: 14px;
}
.mode-tabs-3 {
  grid-template-columns: repeat(3, 1fr);
}
.team-meta-inputs {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
.team-card {
  display: grid;
  gap: 4px;
  padding: 10px 12px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
}
.team-ok {
  color: var(--green);
}
.mode-tabs button {
  padding: 6px 8px;
  font-size: 12.5px;
  color: var(--muted);
}
.mode-tabs button[aria-selected='true'] {
  background: var(--card);
  color: var(--blue);
  font-weight: 600;
}
.format-badges {
  gap: 6px;
  flex-wrap: wrap;
}
.fmt-pill {
  font-size: 11px;
  font-weight: 500;
  padding: 2px 8px;
  border-radius: 99px;
  background: var(--soft);
  color: var(--blue);
}
.desc {
  font-size: 12.5px;
  color: var(--muted);
  margin: 0;
  line-height: 1.5;
}
.dropzone {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  padding: 16px 14px;
  border-radius: 10px;
  border: 1.5px dashed color-mix(in srgb, var(--accent) 42%, var(--line));
  background: var(--page);
  color: var(--sub);
  cursor: pointer;
  text-align: center;
  font-size: 12.5px;
  transition: border-color 0.2s, background 0.2s;
}
.dropzone:hover,
.dropzone.dragging {
  border-color: var(--accent);
  background: var(--soft);
  color: var(--blue);
}
.dropzone small {
  color: var(--muted);
  font-size: 11px;
}
.dropzone input[type='file'] {
  position: absolute;
  inset: 0;
  opacity: 0;
  cursor: pointer;
}
.summary-bar {
  font-size: 12px;
  color: var(--sub);
  flex-wrap: wrap;
  gap: 6px;
}
.detected-tag {
  font-size: 11px;
  font-weight: 600;
  padding: 1px 7px;
  border-radius: 6px;
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
}
.pwd-hint {
  padding: 8px 10px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--accent) 10%, var(--page));
  border: 1px solid color-mix(in srgb, var(--accent) 26%, var(--line));
  color: var(--sub);
  font-size: 11.5px;
  line-height: 1.45;
  gap: 8px;
  align-items: flex-start;
}
.pwd-hint svg {
  flex: none;
  color: var(--blue);
  margin-top: 1px;
}
.preview {
  max-height: 170px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 9px;
  padding: 4px 10px;
  background: var(--page);
}
.preview-row {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 6px 0;
  font-size: 12px;
}
.preview-row + .preview-row {
  border-top: 1px solid var(--line);
}
.env-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  flex: none;
}
.prev-name {
  font-weight: 500;
  color: var(--ink);
  max-width: 140px;
}
.prev-group {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--hover);
  color: var(--sub);
  max-width: 90px;
}
.prev-note {
  font-size: 11px;
  color: var(--muted);
  max-width: 120px;
}
.prev-addr {
  margin-left: auto;
  color: var(--blue);
  font-size: 11.5px;
  flex: none;
}
.more-tip {
  font-size: 11.5px;
  color: var(--muted);
  margin: 6px 0 2px;
}
.export-actions {
  gap: 8px;
  flex-wrap: wrap;
}
</style>
