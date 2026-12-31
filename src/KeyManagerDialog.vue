<script setup lang="ts">
import { onMounted, reactive, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Check, Copy, KeyRound, Lock, Plus, RefreshCw, Send, ShieldCheck } from 'lucide-vue-next'
import Modal from './Modal.vue'
import { label, type Tab } from './model'

interface LocalKeyInfo {
  name: string
  privatePath?: string
  publicPath: string
  algorithm: string
  fingerprint: string
  comment: string
  encrypted: boolean
}

const props = defineProps<{ current?: Tab }>()
const emit = defineEmits<{ close: []; notify: [text: string] }>()

const keys = shallowRef<LocalKeyInfo[]>([])
const loading = shallowRef(true)
const creating = shallowRef(false)
const deploying = shallowRef('')
const error = shallowRef('')
const status = shallowRef('')
const showCreate = shallowRef(false)
const draft = reactive({
  name: 'id_ed25519_novashell',
  algorithm: 'ed25519',
  comment: 'novashell',
  passphrase: '',
})

async function refresh() {
  loading.value = true
  error.value = ''
  try {
    keys.value = await invoke<LocalKeyInfo[]>('key_list')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function generate() {
  if (creating.value) return
  creating.value = true
  error.value = ''
  status.value = ''
  try {
    const created = await invoke<LocalKeyInfo>('key_generate', {
      name: draft.name.trim(),
      algorithm: draft.algorithm,
      passphrase: draft.passphrase || null,
      comment: draft.comment.trim() || null,
    })
    draft.passphrase = ''
    showCreate.value = false
    status.value = `已生成密钥对 ${created.name}（保存在 ~/.ssh）`
    emit('notify', `已生成 SSH 密钥 ${created.name}`)
    await refresh()
  } catch (e) {
    error.value = String(e)
  } finally {
    creating.value = false
  }
}

async function copyPub(item: LocalKeyInfo) {
  error.value = ''
  try {
    const pub = await invoke<string>('key_read_pub', { path: item.publicPath })
    await navigator.clipboard.writeText(pub)
    emit('notify', `已复制公钥 ${item.name}.pub`)
  } catch (e) {
    error.value = String(e)
  }
}

async function deploy(item: LocalKeyInfo) {
  if (!props.current?.native || props.current.state !== 'ready' || deploying.value) return
  deploying.value = item.publicPath
  error.value = ''
  status.value = ''
  try {
    const msg = await invoke<string>('key_deploy_to_session', {
      id: props.current.id,
      pubKeyPath: item.publicPath,
    })
    status.value = `${label(props.current)}：${msg}`
    emit('notify', msg)
  } catch (e) {
    error.value = String(e)
  } finally {
    deploying.value = ''
  }
}

onMounted(refresh)
</script>

<template>
  <Modal class="key-modal" title="SSH 密钥管理中心" :busy="creating || !!deploying" @close="emit('close')">
    <template #icon><KeyRound class="hero-icon" /></template>

    <div class="between key-head">
      <small>管理本机 <code>~/.ssh</code> 密钥对，支持纯 Rust 生成与 Windows 一键免密部署（ssh-copy-id）</small>
      <div class="row">
        <button type="button" class="secondary" :disabled="loading" @click="refresh">
          <RefreshCw :size="14" />刷新
        </button>
        <button type="button" class="primary" @click="showCreate = !showCreate">
          <Plus :size="14" />生成新密钥
        </button>
      </div>
    </div>

    <form v-if="showCreate" class="gen-form stack" @submit.prevent="generate">
      <div class="gen-grid">
        <label class="field">
          <span>密钥文件名</span>
          <input v-model.trim="draft.name" required maxlength="48" spellcheck="false" />
        </label>
        <label class="field">
          <span>加密算法</span>
          <select v-model="draft.algorithm">
            <option value="ed25519">Ed25519（推荐·高性能）</option>
            <option value="ecdsa">ECDSA-P256</option>
          </select>
        </label>
      </div>
      <div class="gen-grid">
        <label class="field">
          <span>备注（Comment）</span>
          <input v-model.trim="draft.comment" maxlength="96" placeholder="例如 work@windows" />
        </label>
        <label class="field">
          <span>私钥保护口令（可选，留空不加密）</span>
          <input v-model="draft.passphrase" type="password" autocomplete="new-password" placeholder="可选" />
        </label>
      </div>
      <div class="actions gen-actions">
        <button type="button" @click="showCreate = false">取消</button>
        <button class="primary" :disabled="creating"><Check :size="14" />{{ creating ? '生成中…' : '立即生成' }}</button>
      </div>
    </form>

    <p v-if="status" class="key-ok row" role="status"><ShieldCheck :size="15" />{{ status }}</p>
    <p v-if="error" class="error" role="alert">{{ error }}</p>

    <div v-if="loading" class="key-empty">正在扫描本机 ~/.ssh 目录…</div>
    <div v-else-if="!keys.length" class="key-empty">
      <KeyRound :size="28" />
      <strong>未检测到本地 SSH 公钥</strong>
      <small>点击右上角「生成新密钥」即可一键创建 Ed25519 密钥对。</small>
    </div>
    <div v-else class="key-list">
      <div v-for="k in keys" :key="k.publicPath" class="key-card">
        <div class="between">
          <div class="row">
            <strong>{{ k.name }}</strong>
            <span class="algo">{{ k.algorithm }}</span>
            <span v-if="k.encrypted" class="enc row" title="私钥受口令保护"><Lock :size="11" />已加密</span>
          </div>
          <div class="row">
            <button type="button" class="secondary mini-btn" title="复制 .pub 公钥内容" @click="copyPub(k)">
              <Copy :size="13" />复制公钥
            </button>
            <button
              v-if="current?.native && current.state === 'ready'"
              type="button"
              class="primary mini-btn"
              :disabled="deploying === k.publicPath"
              :title="`将 ${k.name}.pub 写入 ${label(current)} 的 ~/.ssh/authorized_keys`"
              @click="deploy(k)"
            >
              <Send :size="13" />{{ deploying === k.publicPath ? '部署中…' : `部署到 ${label(current)}` }}
            </button>
          </div>
        </div>
        <code class="fp">{{ k.fingerprint }}</code>
        <small v-if="k.comment">备注：{{ k.comment }}</small>
      </div>
    </div>
  </Modal>
</template>

<style scoped>
.key-modal {
  width: min(680px, 95vw);
}
.key-head {
  gap: 10px;
  margin-bottom: 12px;
}
.gen-form {
  padding: 12px;
  border-radius: 10px;
  background: var(--page);
  border: 1px solid var(--line);
  margin-bottom: 12px;
}
.gen-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
.gen-actions {
  margin-top: 4px !important;
}
.key-ok {
  padding: 8px 10px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--green) 14%, transparent);
  color: var(--green);
  margin-bottom: 10px;
  font-size: 12.5px;
}
.key-empty {
  padding: 26px 12px;
  text-align: center;
  display: grid;
  justify-items: center;
  gap: 8px;
  color: var(--muted);
}
.key-list {
  display: grid;
  gap: 8px;
  max-height: 48vh;
  overflow: auto;
}
.key-card {
  padding: 10px 12px;
  border-radius: 9px;
  background: var(--page);
  border: 1px solid var(--line);
  display: grid;
  gap: 5px;
}
.algo,
.enc {
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  background: var(--soft);
  color: var(--blue);
}
.enc {
  background: color-mix(in srgb, var(--green) 16%, transparent);
  color: var(--green);
  gap: 3px;
}
.fp {
  font-size: 11.5px;
  color: var(--muted);
  overflow-wrap: anywhere;
}
.mini-btn {
  padding: 4px 9px;
  font-size: 12px;
}
</style>
