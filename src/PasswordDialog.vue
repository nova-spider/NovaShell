<script setup lang="ts">
import { nextTick, onMounted, shallowRef, useTemplateRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Eye, EyeOff, ShieldCheck } from 'lucide-vue-next'
import { endpoint, vaulted, type Host, type Credentials } from './model'
import { askConfirm } from './useConfirm'
import Modal from './Modal.vue'
const props = defineProps<{
  target: Host
  allowSave: boolean
  initialPassword?: string
  mfaPrompt?: string
}>()
const emit = defineEmits<{ close: []; done: [secret?: Credentials]; forget: [] }>()
const secret = useTemplateRef<HTMLInputElement>('secret')
const otpInput = useTemplateRef<HTMLInputElement>('otpInput')
const pin = shallowRef(''),
  error = shallowRef(''),
  busy = shallowRef(false),
  visible = shallowRef(false)
const remember = shallowRef(props.allowSave && !props.initialPassword && !props.target.identity && !props.mfaPrompt),
  probing = shallowRef(false)
const { host, port, user, jump, identity } = props.target
async function probe() {
  probing.value = true
  error.value = ''
  try {
    pin.value = await invoke<string>('fingerprint', {
      host,
      port,
      user,
      jump: jump || null,
      identity: identity || null,
    })
    if (props.initialPassword) {
      await nextTick()
      if (secret.value) secret.value.value = props.initialPassword
    }
  } catch (e) {
    error.value = String(e)
  } finally {
    probing.value = false
  }
}
onMounted(probe)
async function store() {
  if (!secret.value || !pin.value || busy.value) return
  const otp = otpInput.value?.value.trim() || undefined
  const auth: Credentials = { pin: pin.value, password: secret.value.value, ...(otp ? { otp } : {}) }
  secret.value.value = ''
  if (otpInput.value) otpInput.value.value = ''
  visible.value = false
  if (!remember.value || otp) {
    emit('done', auth)
    return
  }
  busy.value = true
  try {
    await invoke('remember', { host, port, user, ...auth, jump: jump || null })
    emit('done')
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
async function forget() {
  if (
    !(await askConfirm({
      title: '忘记主机密码',
      message: '确定从 Windows 凭据管理器删除此主机已保存的密码？',
      confirmText: '删除密码',
      danger: true,
    }))
  )
    return
  busy.value = true
  try {
    await invoke('forget', { host, port, user })
    emit('forget')
  } catch (e) {
    error.value = String(e)
  } finally {
    busy.value = false
  }
}
</script>
<template>
  <Modal title="验证主机身份" :busy="busy" @close="emit('close')">
    <template #icon><ShieldCheck class="hero-icon" /></template>
    <form @submit.prevent="store" autocomplete="off">
      <div class="stack">
        <strong>{{ endpoint(target) }}</strong>
        <p v-if="probing" role="status">正在获取 SSH 主机指纹…</p>
        <template v-else-if="pin">
          <code>{{ pin }}</code>
          <label class="check"><input type="checkbox" required />我已通过可信渠道核对以上主机指纹</label>
          <label class="field"
            >{{ target.identity ? '私钥口令（未加密则留空）' : 'SSH 登录密码' }}
            <span class="row">
              <input
                ref="secret"
                :type="visible ? 'text' : 'password'"
                autocomplete="current-password"
                :required="!target.identity"
                :disabled="busy"
              />
              <button
                type="button"
                class="icon"
                :aria-pressed="visible"
                :aria-label="visible ? '隐藏密码' : '显示密码'"
                :title="visible ? '隐藏密码' : '显示密码'"
                @click="visible = !visible"
              >
                <EyeOff v-if="visible" /><Eye v-else />
              </button>
            </span>
          </label>
          <label v-if="!target.identity" class="field"
            >{{ mfaPrompt || '动态验证码 / OTP（如堡垒机开启双因素认证时填写）' }}
            <input
              ref="otpInput"
              type="text"
              inputmode="numeric"
              autocomplete="one-time-code"
              :required="!!mfaPrompt"
              :disabled="busy"
              placeholder="可选，6 位动态码"
              maxlength="32"
            />
          </label>
          <p v-if="target.identity">口令仅供本次登录，不会保存。</p>
          <label v-else-if="allowSave" class="check"
            ><input type="checkbox" v-model="remember" :disabled="busy || vaulted(target)" />由 Windows
            凭据管理器记住密码</label
          >
          <p v-else>临时登录，本次密码不会保存。</p>
        </template>
      </div>
      <p class="error" role="alert" v-if="error">{{ error }}</p>
      <div class="actions">
        <button v-if="vaulted(target)" type="button" class="danger" :disabled="busy" @click="forget">
          忘记密码
        </button>
        <button type="button" :disabled="busy" @click="emit('close')">取消</button>
        <button v-if="pin" class="primary" :disabled="busy">
          {{ busy ? '正在验证…' : remember ? '验证并保存连接' : '连接' }}
        </button>
        <button v-else-if="!probing" type="button" class="primary" @click="probe">重新获取指纹</button>
      </div>
    </form>
  </Modal>
</template>
<style scoped>
strong,
code {
  overflow-wrap: anywhere;
}
code {
  display: block;
  background: var(--soft);
  padding: 14px;
  border-radius: 8px;
  color: var(--blue);
}
</style>
