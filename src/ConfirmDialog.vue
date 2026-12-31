<script setup lang="ts">
import { AlertTriangle, HelpCircle } from 'lucide-vue-next'
import Modal from './Modal.vue'
import { useConfirmState } from './useConfirm'

const { request, finish } = useConfirmState()
</script>

<template>
  <Modal
    v-if="request"
    class="confirm-dialog"
    :title="request.title"
    @close="finish(false)"
  >
    <template #icon>
      <AlertTriangle v-if="request.danger" class="hero-icon danger-icon" />
      <HelpCircle v-else class="hero-icon" />
    </template>
    <p class="confirm-message">{{ request.message }}</p>
    <pre v-if="request.detail" class="confirm-detail">{{ request.detail }}</pre>
    <div class="actions">
      <button type="button" class="secondary" @click="finish(false)">
        {{ request.cancelText || '取消' }}
      </button>
      <button
        type="button"
        autofocus
        :class="request.danger ? 'danger-solid' : 'primary'"
        @click="finish(true)"
      >
        {{ request.confirmText || '确定' }}
      </button>
    </div>
  </Modal>
</template>

<style scoped>
.confirm-dialog {
  width: min(440px, 92vw);
}
.danger-icon {
  color: var(--danger) !important;
}
.confirm-message {
  color: var(--ink);
  font-size: 13.5px;
  line-height: 1.65;
  white-space: pre-line;
  overflow-wrap: anywhere;
}
.confirm-detail {
  margin: 12px 0 0;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--page);
  border: 1px solid var(--line);
  color: var(--sub);
  font-size: 12px;
  line-height: 1.5;
  max-height: 150px;
  overflow: auto;
  white-space: pre-wrap;
  word-break: break-all;
}
.danger-solid {
  background: var(--danger);
  color: #fff;
  font-weight: 600;
  padding-inline: 18px;
}
.danger-solid:hover:not(:disabled) {
  filter: brightness(1.08);
  background: var(--danger);
  color: #fff;
}
</style>
