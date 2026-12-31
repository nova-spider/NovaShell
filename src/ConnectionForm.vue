<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, useId, useTemplateRef } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import {
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  Cpu,
  Eye,
  EyeOff,
  FolderOpen,
  Loader2,
  Monitor,
  PlugZap,
  Plus,
  RefreshCw,
  Server,
  ShieldCheck,
  Trash2,
  X,
  XCircle,
} from 'lucide-vue-next'
import {
  hostColor,
  hostColorLabel,
  hostColors,
  key,
  profile,
  quickTarget,
  vaulted,
  type ConnectionTestResult,
  type Host,
  type HostEnv,
  type HostProtocol,
  type TunnelKind,
  type TunnelSpec,
} from './model'
import { askConfirm } from './useConfirm'
import Modal from './Modal.vue'
const props = defineProps<{ seed: Host; editing: boolean; hosts: Host[]; groupNames?: string[] }>()
const emit = defineEmits<{
  close: []
  connect: [h: Host, save: boolean, oneTimePassword?: string]
  save: [h: Host]
  remove: [h: Host]
  forgot: [h: Host]
}>()
const draft = reactive({
  ...props.seed,
  color: hostColor(props.seed),
  protocol: (props.seed.protocol ?? 'ssh') as HostProtocol,
  native: props.seed.protocol ? props.seed.protocol === 'ssh' : true,
  x11: !!props.seed.x11,
  x11Display: props.seed.x11Display ?? '127.0.0.1:0.0',
  forwardAgent: !!props.seed.forwardAgent,
  serialPort: props.seed.serialPort ?? 'COM3',
  baudRate: props.seed.baudRate ?? 115200,
  rdpFullscreen: !!props.seed.rdpFullscreen,
})
const serialPorts = shallowRef<string[]>([])
const baudOptions = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600]
async function refreshSerialPorts() {
  if (!isTauri()) return
  try {
    const list = await invoke<string[]>('serial_list')
    serialPorts.value = list
    if (list.length && (!draft.serialPort || !list.includes(draft.serialPort))) {
      draft.serialPort = list[0]
    }
  } catch {}
}
onMounted(() => {
  if (draft.protocol === 'serial') void refreshSerialPorts()
})
function switchProtocol(next: HostProtocol) {
  draft.protocol = next
  draft.native = next === 'ssh'
  if (next === 'rdp' && (!draft.port || draft.port === 22)) draft.port = 3389
  if (next === 'ssh' && (!draft.port || draft.port === 3389)) draft.port = 22
  if (next === 'serial') void refreshSerialPorts()
  invalidateTest()
}
const save = shallowRef(true)
const rememberPassword = shallowRef(true)
const tunnel = shallowRef(!!draft.forward)
const privateKey = shallowRef(!!draft.identity)
const showPassword = shallowRef(false)
const revealingPassword = shallowRef(false)
const copiedPassword = shallowRef(false)
let loadedVaultPassword = ''
let copyPwdTimer = 0
const clearedPassword = shallowRef(false)
const formTab = shallowRef<'basic' | 'advanced' | 'tunnels'>('basic')
const busy = shallowRef(false)

// Smart-paste: pasting "ssh -p 2222 root@10.0.0.1" or "root@10.0.0.1:2222" into Host fills host/port/user automatically.
function onHostPaste(e: ClipboardEvent) {
  if (draft.protocol !== 'ssh') return
  const raw = e.clipboardData?.getData('text')?.trim()
  if (!raw || (!raw.includes('@') && !raw.startsWith('ssh ') && !/:\d+$/.test(raw))) return
  const parsed = quickTarget(raw)
  if (!parsed) return
  e.preventDefault()
  draft.host = parsed.host
  if (parsed.port) draft.port = parsed.port
  if (parsed.user) draft.user = parsed.user
  invalidateTest()
}
const testing = shallowRef(false)
let revision = 0
function invalidateTest() {
  revision++
  testResult.value = undefined
  error.value = ''
}
const testResult = shallowRef<ConnectionTestResult>()
const passwordInput = useTemplateRef<HTMLInputElement>('passwordInput')
const passwordId = useId()
const passwordHintId = useId()
const forward = reactive({ ...(draft.forward ?? { localPort: 8080, target: '127.0.0.1', targetPort: 80 }) })
const autoTunnels = ref<TunnelSpec[]>((props.seed.tunnels ?? []).map((t) => ({ ...t })))
const newTunnelKind = shallowRef<TunnelKind>('local')
const newLocalPort = shallowRef(3307)
const newRemotePort = shallowRef(8080)
const newTargetHost = shallowRef('127.0.0.1')
const newTargetPort = shallowRef(3306)
function addAutoTunnel() {
  const kind = newTunnelKind.value
  const spec: TunnelSpec =
    kind === 'local'
      ? {
          kind: 'local',
          localPort: Number(newLocalPort.value) || 0,
          remotePort: 0,
          targetHost: newTargetHost.value.trim() || '127.0.0.1',
          targetPort: Number(newTargetPort.value) || 0,
        }
      : kind === 'remote'
        ? {
            kind: 'remote',
            localPort: 0,
            remotePort: Number(newRemotePort.value) || 0,
            targetHost: newTargetHost.value.trim() || '127.0.0.1',
            targetPort: Number(newTargetPort.value) || 0,
          }
        : {
            kind: 'socks5',
            localPort: Number(newLocalPort.value) || 1080,
            remotePort: 0,
            targetHost: '',
            targetPort: 0,
          }
  if (
    (spec.kind === 'local' && (spec.localPort < 1 || spec.localPort > 65535 || spec.targetPort < 1 || spec.targetPort > 65535)) ||
    (spec.kind === 'remote' && (spec.remotePort < 1 || spec.remotePort > 65535 || spec.targetPort < 1 || spec.targetPort > 65535)) ||
    (spec.kind === 'socks5' && (spec.localPort < 1 || spec.localPort > 65535))
  ) {
    error.value = '请检查隧道端口号（1-65535）'
    return
  }
  if (autoTunnels.value.length >= 16) {
    error.value = '单台主机最多预设 16 条自动隧道'
    return
  }
  autoTunnels.value.push(spec)
  error.value = ''
}
function removeAutoTunnel(idx: number) {
  autoTunnels.value.splice(idx, 1)
}
function tunnelSummary(t: TunnelSpec): string {
  if (t.kind === 'local') return `-L 127.0.0.1:${t.localPort} → ${t.targetHost}:${t.targetPort}`
  if (t.kind === 'remote') return `-R 远端:${t.remotePort} → ${t.targetHost}:${t.targetPort}`
  return `-D SOCKS5 127.0.0.1:${t.localPort}`
}
const error = shallowRef('')
const groupMenuOpen = shallowRef(false)
const groups = computed(() => [
  ...new Set([...(props.groupNames ?? []), ...props.hosts.map((h) => h.group).filter((g): g is string => !!g)]),
])
const filteredGroups = computed(() => {
  const q = (draft.group ?? '').trim().toLowerCase()
  if (!q || groups.value.some((g) => g.toLowerCase() === q)) return groups.value
  const matched = groups.value.filter((g) => g.toLowerCase().includes(q))
  return matched.length ? matched : groups.value
})
function selectGroupOption(name: string) {
  draft.group = name
  groupMenuOpen.value = false
}
const isCustomColor = computed(
  () => !!draft.color && !hostColors.some((c) => c.hex === draft.color),
)
const activeColorText = computed(() => hostColorLabel(draft) || '默认无色')
function pickPresetColor(hex: string, env?: HostEnv) {
  draft.color = hex
  draft.env = env ?? ''
}
function pickCustomColor(e: Event) {
  const hex = (e.target as HTMLInputElement).value.toLowerCase()
  draft.color = hex
  draft.env = ''
}
function clearColor() {
  draft.color = ''
  draft.env = ''
}
const sameEndpoint = computed(
  () =>
    draft.host.toLowerCase() === props.seed.host.toLowerCase() &&
    draft.port === props.seed.port &&
    draft.user === props.seed.user,
)
const hasSavedPassword = computed(
  () => props.editing && vaulted(props.seed) && !clearedPassword.value && sameEndpoint.value,
)
const endpointChangedWithVault = computed(
  () => props.editing && vaulted(props.seed) && !clearedPassword.value && !sameEndpoint.value,
)
const advancedCount = computed(() => {
  let n = 0
  if (draft.note?.trim()) n++
  if (draft.protocol === 'ssh') {
    if (draft.jump?.trim()) n++
    if (draft.x11) n++
    if (draft.forwardAgent) n++
  }
  return n
})
const tunnelCount = computed(() => autoTunnels.value.length + (tunnel.value ? 1 : 0))

async function toggleShowPassword() {
  if (busy.value || revealingPassword.value) return
  const el = passwordInput.value
  if (showPassword.value) {
    showPassword.value = false
    if (el && loadedVaultPassword && el.value === loadedVaultPassword) {
      el.value = ''
      loadedVaultPassword = ''
    }
    return
  }
  // When editing a host with a saved password and input is blank, fetch from Windows Credential Manager on demand.
  if (el && !el.value && hasSavedPassword.value && isTauri()) {
    revealingPassword.value = true
    error.value = ''
    try {
      const pwd = await invoke<string | null>('reveal_password', {
        host: props.seed.host,
        port: props.seed.port,
        user: props.seed.user,
      })
      if (pwd) {
        el.value = pwd
        loadedVaultPassword = pwd
        showPassword.value = true
      } else {
        error.value = '凭据管理器中未找到已保存密码，请重新输入。'
      }
    } catch (e) {
      error.value = String(e)
    } finally {
      revealingPassword.value = false
    }
    return
  }
  showPassword.value = true
}

async function copyShownPassword() {
  const val = passwordInput.value?.value
  if (!val) return
  try {
    await navigator.clipboard.writeText(val)
    copiedPassword.value = true
    window.clearTimeout(copyPwdTimer)
    copyPwdTimer = window.setTimeout(() => (copiedPassword.value = false), 1800)
  } catch {
    error.value = '无法复制到剪贴板'
  }
}

onBeforeUnmount(() => {
  window.clearTimeout(copyPwdTimer)
  if (passwordInput.value) passwordInput.value.value = ''
  loadedVaultPassword = ''
})
async function choose() {
  try {
    const path = await invoke<string | null>('choose_identity')
    if (path) { invalidateTest(); draft.identity = path }
  } catch {
    error.value = '无法打开 Windows 文件选择器'
  }
}
async function forgetSaved() {
  if (busy.value || testing.value) return
  if (
    !(await askConfirm({
      title: '清除已保存密码',
      message: '将从 Windows 凭据管理器中删除此主机已保存的密码，下次连接需重新输入。',
      confirmText: '清除密码',
      danger: true,
    }))
  )
    return
  busy.value = true
  error.value = ''
  try {
    await invoke('forget', { host: props.seed.host, port: props.seed.port, user: props.seed.user })
    invalidateTest()
    clearedPassword.value = true
    loadedVaultPassword = ''
    if (passwordInput.value) passwordInput.value.value = ''
    showPassword.value = false
    emit('forgot', props.seed)
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
function saveOnly(event: MouseEvent) {
  const form = (event.currentTarget as HTMLButtonElement).form
  if (form?.reportValidity()) void submit(true)
}
async function runTest() {
  if (testing.value || busy.value) return
  if (!profile(draft) || (privateKey.value && !draft.identity)) {
    error.value = '请检查主机地址、用户名、端口和私钥设置。'
    return
  }
  const current = revision
  testing.value = true
  error.value = ''
  testResult.value = undefined
  try {
    const typedPassword = draft.native && !privateKey.value ? (passwordInput.value?.value ?? '') : ''
    const result = await invoke<ConnectionTestResult>('test_connection', {
      host: draft.host,
      port: Number(draft.port),
      user: draft.user || '',
      password: typedPassword || null,
      identity: draft.native && privateKey.value ? draft.identity || null : null,
      useVault: draft.native && !privateKey.value && !typedPassword && hasSavedPassword.value,
      jump: draft.jump || null,
    })
    if (current === revision) testResult.value = result
  } catch (e) {
    if (current !== revision) return
    testResult.value = {
      ok: false,
      latencyMs: 0,
      authenticated: false,
      message: String(e),
    }
  } finally {
    testing.value = false
  }
}
async function submit(only = false) {
  if (busy.value || testing.value) return
  const isSsh = draft.protocol === 'ssh'
  if (isSsh && draft.native && privateKey.value && !draft.identity) {
    error.value = '请先选择 SSH 私钥。'
    return
  }
  const rawInputPassword = isSsh && draft.native && !privateKey.value ? (passwordInput.value?.value ?? '') : ''
  const unchangedRevealed = !!loadedVaultPassword && rawInputPassword === loadedVaultPassword
  const typedPassword = unchangedRevealed ? '' : rawInputPassword
  const shouldStorePassword =
    isSsh && draft.native && !privateKey.value && !!typedPassword && save.value && rememberPassword.value
  if (only && isSsh && draft.native && !privateKey.value && typedPassword && !rememberPassword.value) {
    error.value = '仅保存时请勾选「记住密码」，或点击「连接」临时使用本次密码。'
    return
  }
  const keepSaved = isSsh && draft.native && !privateKey.value && (shouldStorePassword || hasSavedPassword.value)
  const data = profile(
    {
      ...draft,
      protocol: draft.protocol,
      host: draft.protocol === 'serial' ? draft.serialPort : draft.host,
      native: isSsh,
      identity: isSsh && draft.native && !privateKey.value ? undefined : isSsh ? draft.identity : undefined,
      saved: keepSaved,
      forward: isSsh && tunnel.value ? forward : undefined,
      tunnels: isSsh && autoTunnels.value.length ? autoTunnels.value.map((t) => ({ ...t })) : undefined,
      x11: isSsh ? draft.x11 : undefined,
      x11Display: isSsh && draft.x11 ? draft.x11Display : undefined,
      forwardAgent: isSsh ? draft.forwardAgent : undefined,
    },
    true,
  )
  if (!data) {
    error.value = '请检查主机名、用户名和端口。'
    return
  }
  const duplicate = props.hosts.find(
    (h) => key(h) === key(data) && (!props.editing || key(h) !== key(props.seed)),
  )
  if (duplicate && save.value) {
    error.value = '该用户和主机已保存。请编辑已有主机，或取消勾选保存。'
    return
  }
  if (shouldStorePassword) {
    busy.value = true
    error.value = ''
    try {
      await invoke('save_password', {
        host: data.host,
        port: data.port,
        user: data.user,
        password: typedPassword,
      })
    } catch (e) {
      error.value = String(e)
      busy.value = false
      return
    }
    busy.value = false
  }
  if (passwordInput.value) passwordInput.value.value = ''
  loadedVaultPassword = ''
  showPassword.value = false
  if (only) emit('save', data)
  else emit('connect', data, save.value, !shouldStorePassword && typedPassword ? typedPassword : undefined)
}
</script>
<template>
  <Modal class="connection-dialog" :title="editing ? '编辑主机' : '新建连接'" :busy="busy" @close="emit('close')">
    <template #icon><Server class="hero-icon" /></template>
    <form @submit.prevent="submit()" @input="invalidateTest">
      <div class="stack">
        <div class="proto-tabs" role="tablist" aria-label="连接协议">
          <button type="button" role="tab" :aria-selected="draft.protocol === 'ssh'" @click="switchProtocol('ssh'); formTab = 'basic'">
            <Server :size="14" />SSH 终端
          </button>
          <button type="button" role="tab" :aria-selected="draft.protocol === 'rdp'" @click="switchProtocol('rdp'); formTab = 'basic'">
            <Monitor :size="14" />RDP 远程桌面
          </button>
          <button type="button" role="tab" :aria-selected="draft.protocol === 'serial'" @click="switchProtocol('serial'); formTab = 'basic'">
            <Cpu :size="14" />串口 (COM)
          </button>
        </div>

        <div class="form-subtabs" role="tablist" aria-label="主机配置分页">
          <button type="button" role="tab" :aria-selected="formTab === 'basic'" @click="formTab = 'basic'">
            基本连接
          </button>
          <button type="button" role="tab" :aria-selected="formTab === 'advanced'" @click="formTab = 'advanced'">
            {{ draft.protocol === 'ssh' ? '高级 / 跳板' : '备注说明' }}
            <span v-if="advancedCount" class="adv-badge">{{ advancedCount }}</span>
          </button>
          <button
            v-if="draft.protocol === 'ssh'"
            type="button"
            role="tab"
            :aria-selected="formTab === 'tunnels'"
            @click="formTab = 'tunnels'"
          >
            隧道转发
            <span v-if="tunnelCount" class="adv-badge">{{ tunnelCount }}</span>
          </button>
        </div>

        <div v-show="formTab === 'basic'" class="stack">
        <div v-if="draft.protocol === 'serial'" class="pair-serial">
          <label class="field"
            >串口设备 (COM)
            <span class="row">
              <input
                v-model.trim="draft.serialPort"
                required
                list="serial-ports"
                placeholder="例如 COM3"
                :disabled="busy"
                spellcheck="false"
              />
              <button type="button" class="icon" title="扫描可用串口" @click="refreshSerialPorts">
                <RefreshCw :size="14" />
              </button>
              <datalist id="serial-ports"><option v-for="p in serialPorts" :key="p" :value="p" /></datalist>
            </span>
          </label>
          <label class="field"
            >波特率 (bps)
            <select v-model.number="draft.baudRate" :disabled="busy">
              <option v-for="b in baudOptions" :key="b" :value="b">{{ b }}</option>
            </select>
          </label>
        </div>
        <div v-else class="pair">
          <label class="field"
            >主机地址<input
              autofocus
              required
              v-model.trim="draft.host"
              placeholder="IP 地址或域名（支持粘贴 ssh 命令）"
              :disabled="busy"
              maxlength="253"
              spellcheck="false"
              @paste="onHostPaste"
          /></label>
          <label class="field"
            >端口<input
              required
              v-model.number="draft.port"
              type="number"
              min="1"
              max="65535"
              :disabled="busy"
          /></label>
          <label class="field"
            >用户名<input
              :required="draft.protocol === 'ssh'"
              v-model.trim="draft.user"
              :placeholder="draft.protocol === 'rdp' ? '可选，如 Administrator' : '例如 ubuntu'"
              :disabled="busy"
              maxlength="128"
              autocomplete="username"
              autocorrect="off"
              autocapitalize="none"
              spellcheck="false"
          /></label>
        </div>
        <div v-if="draft.protocol === 'rdp'" class="between ssh-mode-bar">
          <small>调用 Windows 原生远程桌面 (mstsc.exe)</small>
          <label class="check"><input type="checkbox" :disabled="busy" v-model="draft.rdpFullscreen" />全屏打开</label>
        </div>
        <div v-else-if="draft.protocol === 'serial'" class="ssh-mode-bar">
          <small>直连 Windows 串口（8N1），在内置终端中实时交互</small>
        </div>
        <template v-else>
        <div v-if="draft.native && !privateKey" class="password-block">
          <div class="between">
            <label class="field-label" :for="passwordId">登录密码</label>
            <label class="check auth-toggle"><input type="checkbox" :disabled="busy" v-model="privateKey" />使用私钥登录</label>
          </div>
          <span class="row">
            <input
              :id="passwordId"
              ref="passwordInput"
              :type="showPassword ? 'text' : 'password'"
              autocomplete="current-password"
              :disabled="busy || revealingPassword"
              :aria-describedby="passwordHintId"
              :placeholder="
                hasSavedPassword
                  ? '已保存，点击右侧眼睛查看或直接输入新密码'
                  : '输入 SSH 登录密码（留空则连接时询问）'
              "
            />
            <button
              type="button"
              class="icon"
              :aria-pressed="showPassword"
              :aria-label="showPassword ? '隐藏密码' : '查看密码'"
              :title="showPassword ? '隐藏密码' : hasSavedPassword ? '查看已保存密码' : '显示密码'"
              :disabled="busy || revealingPassword"
              @click="toggleShowPassword"
            >
              <Loader2 v-if="revealingPassword" class="spin" :size="15" />
              <EyeOff v-else-if="showPassword" :size="15" />
              <Eye v-else :size="15" />
            </button>
            <button
              v-if="showPassword"
              type="button"
              class="icon"
              title="复制密码"
              aria-label="复制密码"
              @click="copyShownPassword"
            >
              <Check v-if="copiedPassword" :size="15" /><Copy v-else :size="15" />
            </button>
          </span>
          <div :id="passwordHintId" class="between password-meta">
            <template v-if="hasSavedPassword">
              <small class="row saved-badge"><ShieldCheck :size="13" />已存凭据管理器，下次免密登录</small>
              <button type="button" class="link-danger" :disabled="busy" @click="forgetSaved">清除密码</button>
            </template>
            <template v-else-if="endpointChangedWithVault">
              <small>已修改地址或用户名，请重新输入密码。</small>
            </template>
            <template v-else-if="save">
              <label class="check"
                ><input type="checkbox" :disabled="busy" v-model="rememberPassword" />记住密码（存入 Windows 凭据管理器）</label
              >
            </template>
            <small v-else>未保存主机，密码仅用于本次连接。</small>
          </div>
        </div>
        <div v-else class="password-block">
          <div class="between">
            <label class="field-label">私钥路径</label>
            <label class="check auth-toggle"><input type="checkbox" :disabled="busy" v-model="privateKey" />使用私钥登录</label>
          </div>
          <span class="row">
            <input
              v-model.trim="draft.identity"
              :required="draft.native"
              :disabled="busy"
              :placeholder="draft.native ? '请选择本地 OpenSSH 私钥' : '可选，使用默认密钥或 ssh-agent'"
            />
            <button type="button" class="secondary" :disabled="busy" title="选择私钥" @click="choose">
              <FolderOpen />
            </button>
          </span>
        </div>
        </template>
        <div class="names">
          <label class="field"
            >连接名称<input v-model.trim="draft.name" :disabled="busy" placeholder="可选，默认显示地址" maxlength="64"
          /></label>
          <div class="field group-field">
            <span class="field-label">分组</span>
            <div class="group-picker">
              <input
                v-model.trim="draft.group"
                :disabled="busy"
                placeholder="未分组，可输入或选择"
                maxlength="32"
                autocomplete="off"
                @focus="groupMenuOpen = true"
                @blur="groupMenuOpen = false"
                @keydown.esc.stop="groupMenuOpen = false"
              />
              <button
                v-if="groups.length"
                type="button"
                class="group-toggle"
                tabindex="-1"
                aria-label="展开分组列表"
                :disabled="busy"
                @mousedown.prevent="groupMenuOpen = !groupMenuOpen"
              >
                <ChevronDown :size="14" :class="{ rotated: groupMenuOpen }" />
              </button>
              <div v-if="groupMenuOpen && (filteredGroups.length || draft.group)" class="group-popover" role="listbox">
                <button
                  v-if="draft.group"
                  type="button"
                  class="group-option muted-opt"
                  @mousedown.prevent="selectGroupOption('')"
                >
                  <span>未分组</span>
                </button>
                <button
                  v-for="g in filteredGroups"
                  :key="g"
                  type="button"
                  class="group-option"
                  :class="{ active: draft.group === g }"
                  @mousedown.prevent="selectGroupOption(g)"
                >
                  <span class="clip">{{ g }}</span>
                  <Check v-if="draft.group === g" :size="13" />
                </button>
              </div>
            </div>
          </div>
        </div>
        <div class="color-field">
          <div class="between">
            <span class="field-label">颜色标记</span>
            <span class="color-preview row">
              <i v-if="draft.color" class="preview-dot" :style="{ background: draft.color }" />
              <small>{{ activeColorText }}</small>
            </span>
          </div>
          <div class="color-swatches" role="group" aria-label="选择主机颜色标记">
            <button
              type="button"
              class="swatch swatch-none"
              :aria-pressed="!draft.color"
              title="默认无色"
              :disabled="busy"
              @click="clearColor"
            />
            <button
              v-for="c in hostColors"
              :key="c.hex"
              type="button"
              class="swatch"
              :style="{ background: c.hex }"
              :aria-pressed="draft.color === c.hex"
              :aria-label="c.label"
              :title="c.label"
              :disabled="busy"
              @click="pickPresetColor(c.hex, c.env)"
            >
              <Check v-if="draft.color === c.hex" :size="12" />
            </button>
            <label
              class="swatch swatch-custom"
              :class="{ active: isCustomColor }"
              :style="isCustomColor ? { background: draft.color } : undefined"
              :title="isCustomColor ? `自定义颜色 ${draft.color.toUpperCase()}（点击修改）` : '自定义颜色'"
            >
              <input
                type="color"
                :value="draft.color || '#6366f1'"
                :disabled="busy"
                aria-label="自定义颜色"
                @input="pickCustomColor"
              />
              <Check v-if="isCustomColor" :size="12" />
              <Plus v-else :size="12" />
            </label>
          </div>
        </div>
        </div>

        <div v-show="formTab === 'advanced'" class="stack tab-panel">
          <label class="field"
            >备注说明<input
              v-model.trim="draft.note"
              :disabled="busy"
              placeholder="可选，如：订单中心主节点 / Nginx 入口"
              maxlength="120"
          /></label>
          <template v-if="draft.protocol === 'ssh'">
            <label class="field"
              >跳板机 (ProxyJump)
              <input
                v-model.trim="draft.jump"
                :disabled="busy"
                maxlength="512"
                placeholder="可选，user@bastion:22，多级跳板用逗号分隔"
            /></label>
            <div class="between x11-row">
              <label class="check"
                ><input type="checkbox" :disabled="busy" v-model="draft.x11" />X11 图形转发</label
              >
              <input
                v-if="draft.x11"
                v-model.trim="draft.x11Display"
                class="x11-input"
                placeholder="127.0.0.1:0.0"
                aria-label="X11 DISPLAY"
                :disabled="busy"
              />
              <label class="check"
                ><input type="checkbox" :disabled="busy" v-model="draft.forwardAgent" />SSH Agent 转发 (-A)</label
              >
            </div>
          </template>
        </div>

        <div v-show="formTab === 'tunnels' && draft.protocol === 'ssh'" class="stack tab-panel">
          <div class="preset-tunnels">
            <div class="between">
              <span class="preset-title">自动隧道预设 (-L / -R / SOCKS5)</span>
              <small class="muted">{{ autoTunnels.length }} 条</small>
            </div>
            <div v-if="autoTunnels.length" class="preset-list">
              <div v-for="(t, idx) in autoTunnels" :key="idx" class="preset-item between">
                <code>{{ tunnelSummary(t) }}</code>
                <button type="button" class="icon" title="移除预设隧道" :disabled="busy" @click="removeAutoTunnel(idx)">
                  <X :size="13" />
                </button>
              </div>
            </div>
            <div class="preset-add row">
              <select v-model="newTunnelKind" aria-label="隧道类型" :disabled="busy" class="preset-kind">
                <option value="local">本地 (-L)</option>
                <option value="remote">远端 (-R)</option>
                <option value="socks5">SOCKS5 (-D)</option>
              </select>
              <input
                v-if="newTunnelKind !== 'remote'"
                type="number"
                v-model.number="newLocalPort"
                min="1"
                max="65535"
                placeholder="本地端口"
                aria-label="本地端口"
                class="preset-port"
                :disabled="busy"
              />
              <input
                v-else
                type="number"
                v-model.number="newRemotePort"
                min="1"
                max="65535"
                placeholder="远端端口"
                aria-label="远端端口"
                class="preset-port"
                :disabled="busy"
              />
              <template v-if="newTunnelKind !== 'socks5'">
                <input
                  v-model.trim="newTargetHost"
                  placeholder="目标主机"
                  aria-label="目标主机"
                  class="fill"
                  :disabled="busy"
                />
                <input
                  type="number"
                  v-model.number="newTargetPort"
                  min="1"
                  max="65535"
                  placeholder="目标端口"
                  aria-label="目标端口"
                  class="preset-port"
                  :disabled="busy"
                />
              </template>
              <button type="button" class="secondary" :disabled="busy" @click="addAutoTunnel">
                <Plus :size="13" />添加
              </button>
            </div>
          </div>
          <label class="check"
            ><input type="checkbox" :disabled="busy" v-model="tunnel" />本地端口转发 (-L · 仅监听 127.0.0.1)</label
          >
          <div class="tunnel" v-if="tunnel">
            <label class="field"
              >本地端口<input
                type="number"
                v-model.number="forward.localPort"
                min="1"
                max="65535"
                :disabled="busy"
                required
            /></label>
            <label class="field">目标主机<input v-model.trim="forward.target" :disabled="busy" required /></label>
            <label class="field"
              >目标端口<input
                type="number"
                v-model.number="forward.targetPort"
                min="1"
                max="65535"
                :disabled="busy"
                required
            /></label>
          </div>
        </div>
      </div>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div v-if="testResult" class="test-banner row" :class="testResult.ok ? 'test-ok' : 'test-fail'" role="status">
        <CheckCircle2 v-if="testResult.ok" :size="16" /><XCircle v-else :size="16" />
        <span class="fill">{{ testResult.message }}</span>
      </div>
      <div class="actions">
        <button v-if="editing" type="button" class="danger" :disabled="busy || testing" @click="emit('remove', seed)">
          <Trash2 />移除
        </button>
        <label v-else class="check"><input type="checkbox" :disabled="busy || testing" v-model="save" />保存主机</label>
        <div class="fill" />
        <button
          v-if="draft.protocol === 'ssh'"
          type="button"
          class="secondary"
          :disabled="busy || testing || !draft.host"
          title="探测 SSH 端口延迟并验证账号密码"
          @click="runTest"
        >
          <Loader2 v-if="testing" class="spin" /><PlugZap v-else />{{ testing ? '测试中…' : '测试连接' }}
        </button>
        <button v-if="save" type="button" class="secondary" :disabled="busy || testing" @click="saveOnly">
          仅保存
        </button>
        <button class="primary" :disabled="busy || testing">{{ busy ? '保存中…' : '连接' }}<ArrowRight /></button>
      </div>
    </form>
  </Modal>
</template>
<style scoped>
.connection-dialog {
  width: min(548px, 94vw);
}
.proto-tabs {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 4px;
  padding: 4px;
  border-radius: 9px;
  background: var(--page);
}
.proto-tabs button {
  padding: 6px 8px;
  font-size: 12.5px;
  color: var(--muted);
}
.proto-tabs button[aria-selected='true'] {
  background: var(--card);
  color: var(--blue);
  font-weight: 600;
}
.pair-serial {
  display: grid;
  gap: 12px;
  grid-template-columns: 1fr 150px;
}
.x11-row {
  gap: 12px;
  flex-wrap: wrap;
}
.auth-toggle {
  font-size: 12px;
  color: var(--muted);
}
.form-subtabs {
  display: flex;
  gap: 16px;
  border-bottom: 1px solid var(--line);
  margin: -2px 0 2px;
}
.form-subtabs button {
  padding: 6px 2px 8px;
  border-radius: 0;
  font-size: 12.5px;
  color: var(--muted);
  border-bottom: 2px solid transparent;
  margin-bottom: -1px;
}
.form-subtabs button:hover {
  background: none;
  color: var(--ink);
}
.form-subtabs button[aria-selected='true'] {
  color: var(--blue);
  font-weight: 600;
  border-bottom-color: var(--accent);
}
.adv-badge {
  padding: 0 6px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 600;
  background: var(--soft);
  color: var(--blue);
}
.tab-panel {
  min-height: 170px;
}
.x11-input {
  width: 136px !important;
  padding: 5px 8px !important;
  font-family: var(--mono);
  font-size: 12px;
}
.preset-tunnels {
  display: grid;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
}
.preset-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--ink-soft);
}
.preset-list {
  display: grid;
  gap: 4px;
}
.preset-item {
  padding: 4px 8px;
  border-radius: 6px;
  background: var(--card);
  font-size: 12px;
}
.preset-add {
  gap: 6px;
  flex-wrap: wrap;
}
.preset-kind {
  width: 112px !important;
  flex: none;
  padding: 5px 8px !important;
  font-size: 12px;
}
.preset-port {
  width: 78px !important;
  padding: 5px 6px !important;
  font-size: 12px;
}
.pair,
.names,
.tunnel {
  display: grid;
  gap: 12px;
  grid-template-columns: minmax(0, 1fr) 88px 30%;
}
.names {
  grid-template-columns: 1fr 1fr;
}
.group-field {
  min-width: 0;
}
.group-picker {
  position: relative;
}
.group-picker input {
  padding-right: 30px;
}
.group-toggle {
  position: absolute;
  top: 50%;
  right: 4px;
  transform: translateY(-50%);
  width: 24px;
  height: 24px;
  padding: 0;
  color: var(--muted);
  border-radius: 6px;
}
.group-toggle:hover {
  background: var(--hover);
  color: var(--ink);
}
.group-toggle svg {
  transition: transform 0.15s ease;
}
.group-toggle svg.rotated {
  transform: rotate(180deg);
}
.group-popover {
  position: absolute;
  bottom: calc(100% + 4px);
  left: 0;
  right: 0;
  z-index: 20;
  max-height: 168px;
  overflow: auto;
  padding: 4px;
  border-radius: 9px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: 0 -6px 20px #0b122424;
  display: grid;
  gap: 2px;
}
.group-option {
  width: 100%;
  justify-content: space-between;
  padding: 6px 8px;
  font-size: 12.5px;
  border-radius: 6px;
  color: var(--ink);
}
.group-option:hover {
  background: var(--hover);
}
.group-option.active {
  background: var(--soft);
  color: var(--blue);
  font-weight: 600;
}
.group-option.muted-opt {
  color: var(--muted);
}
.color-field {
  display: grid;
  gap: 7px;
}
.color-preview {
  gap: 5px;
  color: var(--muted);
}
.preview-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}
.color-swatches {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.swatch {
  position: relative;
  width: 22px;
  height: 22px;
  min-width: 22px;
  padding: 0;
  border-radius: 50%;
  border: 2px solid transparent;
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: transform 0.12s ease, box-shadow 0.12s ease;
}
.swatch:hover {
  transform: scale(1.1);
}
.swatch[aria-pressed='true'],
.swatch-custom.active {
  box-shadow: 0 0 0 2px var(--card), 0 0 0 3.5px var(--accent);
}
.swatch-none {
  background: var(--page);
  border-color: var(--line);
}
.swatch-none::after {
  content: '';
  width: 12px;
  height: 1.5px;
  background: var(--muted);
  transform: rotate(-45deg);
  border-radius: 1px;
}
.swatch-custom {
  background: conic-gradient(#ef4444, #f59e0b, #10b981, #3b82f6, #8b5cf6, #ec4899, #ef4444);
  overflow: hidden;
}
.swatch-custom input[type='color'] {
  position: absolute;
  inset: 0;
  opacity: 0;
  width: 100%;
  height: 100%;
  padding: 0;
  border: 0;
  cursor: pointer;
}
.swatch-custom svg {
  pointer-events: none;
  filter: drop-shadow(0 1px 1px #00000055);
}
.tunnel {
  grid-template-columns: 90px minmax(0, 1fr) 90px;
}
.ssh-mode-bar {
  padding: 8px 11px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
}
.password-block {
  display: grid;
  gap: 7px;
  min-width: 0;
}
.field-label {
  color: var(--sub);
}
.password-meta {
  gap: 8px;
}
.saved-badge {
  gap: 5px;
  color: var(--green);
}
.saved-badge svg {
  width: 14px;
  height: 14px;
}
.link-danger {
  padding: 2px 6px;
  font-size: 12px;
  color: var(--danger);
}
.test-banner {
  margin-top: 10px;
  padding: 9px 12px;
  border-radius: 8px;
  font-size: 12.5px;
  line-height: 1.5;
}
.test-ok {
  background: color-mix(in srgb, var(--green) 12%, transparent);
  color: var(--green);
  border: 1px solid color-mix(in srgb, var(--green) 35%, transparent);
}
.test-fail {
  background: color-mix(in srgb, var(--danger) 10%, transparent);
  color: var(--danger);
  border: 1px solid color-mix(in srgb, var(--danger) 30%, transparent);
}
.spin {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
p {
  font-size: 12px;
}
p + .secondary {
  margin-top: 10px;
}
form .stack {
  gap: 12px;
}
form .actions {
  position: sticky;
  bottom: -22px;
  background: var(--card);
  padding: 11px 0 16px;
  margin: 8px 0 -16px;
  box-shadow: 0 -8px 12px var(--card);
}
</style>
