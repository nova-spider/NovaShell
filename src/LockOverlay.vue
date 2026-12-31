<script setup lang="ts">
import { onMounted, shallowRef, useTemplateRef } from 'vue'
import { Lock, Unlock } from 'lucide-vue-next'
import { verifyLockPin } from './crypto'

const props = defineProps<{ pinHash: { salt: string; hash: string } | null }>()
const emit = defineEmits<{ unlock: [] }>()

const input = shallowRef('')
const error = shallowRef('')
const checking = shallowRef(false)
const fieldRef = useTemplateRef<HTMLInputElement>('fieldRef')

async function tryUnlock() {
  if (checking.value) return
  if (!props.pinHash) {
    emit('unlock')
    return
  }
  checking.value = true
  error.value = ''
  try {
    if (await verifyLockPin(input.value, props.pinHash)) {
      input.value = ''
      emit('unlock')
    } else {
      error.value = '解锁口令不正确，请重试'
      fieldRef.value?.select()
    }
  } finally {
    checking.value = false
  }
}

onMounted(() => fieldRef.value?.focus())
</script>

<template>
  <div class="lock-overlay" role="dialog" aria-modal="true" aria-label="NovaShell 已锁定">
    <form class="lock-card stack" @submit.prevent="tryUnlock">
      <div class="lock-badge">
        <Lock :size="28" />
      </div>
      <h2>NovaShell 已锁定</h2>
      <p>所有终端画面已隐藏，活动 SSH 会话与隧道仍在后台保持运行。</p>
      <template v-if="pinHash">
        <input
          ref="fieldRef"
          v-model="input"
          type="password"
          autocomplete="current-password"
          placeholder="输入锁屏口令以恢复工作区"
          aria-label="锁屏口令"
          required
        />
        <p v-if="error" class="error" role="alert">{{ error }}</p>
      </template>
      <button class="primary unlock-btn" :disabled="checking">
        <Unlock :size="16" />{{ checking ? '验证中…' : '解锁工作区' }}
      </button>
    </form>
  </div>
</template>

<style scoped>
.lock-overlay {
  position: fixed;
  inset: 38px 0 0 0;
  z-index: 90;
  background: color-mix(in srgb, var(--page) 92%, transparent);
  backdrop-filter: blur(18px);
  display: grid;
  place-items: center;
  padding: 20px;
}
.lock-card {
  width: min(380px, 92vw);
  padding: 28px 26px;
  border-radius: 16px;
  background: var(--card);
  border: 1px solid var(--line);
  box-shadow: 0 24px 70px #0004;
  text-align: center;
  justify-items: center;
  gap: 12px;
}
.lock-badge {
  width: 56px;
  height: 56px;
  border-radius: 16px;
  background: var(--soft);
  color: var(--blue);
  display: grid;
  place-items: center;
}
.unlock-btn {
  width: 100%;
  padding: 10px 14px;
}
</style>
