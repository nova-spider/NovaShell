<script setup lang="ts">
import { onMounted, useTemplateRef } from 'vue'
import { X } from 'lucide-vue-next'
defineProps<{ title: string; busy?: boolean }>()
const emit = defineEmits<{ close: [] }>()
const box = useTemplateRef<HTMLDialogElement>('box')
onMounted(() => {
  box.value?.showModal()
  box.value?.querySelector<HTMLElement>('[autofocus]')?.focus()
})
</script>
<template>
  <dialog ref="box" class="dialog" :aria-label="title" @cancel.prevent="!busy && emit('close')">
    <div class="heading">
      <h2 class="row"><slot name="icon" />{{ title }}</h2>
      <button class="icon" :disabled="busy" title="关闭" aria-label="关闭" @click="emit('close')">
        <X />
      </button>
    </div>
    <slot />
  </dialog>
</template>
