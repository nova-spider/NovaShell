<script setup lang="ts">
import { computed, onMounted, shallowRef } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { Download, Grid2x2, Image as ImageIcon, Loader2, Maximize2, ZoomIn, ZoomOut } from 'lucide-vue-next'
import type { RemoteText } from './model'
import Modal from './Modal.vue'

interface RemoteImage {
  mime: string
  dataBase64: string
  size: number
}

const props = defineProps<{ file: RemoteText }>()
const emit = defineEmits<{
  close: []
  download: [name: string]
}>()

const loading = shallowRef(true)
const error = shallowRef('')
const img = shallowRef<RemoteImage>()
const zoom = shallowRef(100)
const naturalSize = shallowRef('')
const checkerboard = shallowRef(true)

const src = computed(() => (img.value ? `data:${img.value.mime};base64,${img.value.dataBase64}` : ''))
const sizeLabel = computed(() => {
  const n = img.value?.size ?? 0
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`
  return `${(n / (1024 * 1024)).toFixed(2)} MiB`
})

function onLoad(e: Event) {
  const el = e.target as HTMLImageElement
  if (el.naturalWidth && el.naturalHeight) {
    naturalSize.value = `${el.naturalWidth} × ${el.naturalHeight}`
  }
}

onMounted(async () => {
  loading.value = true
  error.value = ''
  try {
    img.value = await invoke<RemoteImage>('sftp_read_image', {
      id: props.file.id,
      path: props.file.path,
      name: props.file.name,
    })
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
})
</script>
<template>
  <Modal class="img-modal" :title="`图片预览 · ${file.name}`" @close="emit('close')">
    <template #icon><ImageIcon class="hero-icon" /></template>
    <div v-if="loading" class="img-state row"><Loader2 :size="16" class="spin" />正在通过 SFTP 加载图片…</div>
    <p v-else-if="error" class="error" role="alert">{{ error }}</p>
    <template v-else-if="img">
      <div class="img-bar between">
        <div class="row meta">
          <span>{{ img.mime }}</span>
          <span v-if="naturalSize">{{ naturalSize }}</span>
          <span>{{ sizeLabel }}</span>
        </div>
        <div class="row controls">
          <button type="button" class="icon" title="缩小" :disabled="zoom <= 25" @click="zoom = Math.max(25, zoom - 25)">
            <ZoomOut :size="15" />
          </button>
          <span class="zoom-val">{{ zoom }}%</span>
          <button type="button" class="icon" title="放大" :disabled="zoom >= 300" @click="zoom = Math.min(300, zoom + 25)">
            <ZoomIn :size="15" />
          </button>
          <button type="button" class="icon" title="复原 100%" @click="zoom = 100"><Maximize2 :size="14" /></button>
          <button
            type="button"
            class="icon"
            :class="{ active: checkerboard }"
            title="切换透明棋盘格背景"
            @click="checkerboard = !checkerboard"
          >
            <Grid2x2 :size="15" />
          </button>
          <button type="button" class="secondary dl-btn" @click="emit('download', file.name)">
            <Download :size="13" />下载
          </button>
        </div>
      </div>
      <div class="img-stage" :class="{ checker: checkerboard }">
        <img :src="src" :alt="file.name" :style="{ width: zoom === 100 ? 'auto' : zoom + '%' }" @load="onLoad" />
      </div>
    </template>
  </Modal>
</template>
<style scoped>
.img-modal {
  width: min(820px, 94vw);
}
.img-state {
  padding: 32px 0;
  justify-content: center;
  color: var(--muted);
}
.img-bar {
  margin-bottom: 10px;
  gap: 8px;
  flex-wrap: wrap;
}
.meta {
  gap: 8px;
  font: 11.5px var(--mono);
  color: var(--muted);
}
.controls {
  gap: 4px;
}
.controls .active {
  background: var(--soft);
  color: var(--blue);
}
.zoom-val {
  min-width: 40px;
  text-align: center;
  font: 11.5px var(--mono);
  color: var(--sub);
}
.dl-btn {
  padding: 4px 10px;
  font-size: 12px;
  margin-left: 4px;
}
.img-stage {
  max-height: 62vh;
  min-height: 220px;
  overflow: auto;
  border-radius: 10px;
  border: 1px solid var(--line);
  background: var(--page);
  display: grid;
  place-items: center;
  padding: 16px;
}
.img-stage.checker {
  background-image:
    linear-gradient(45deg, color-mix(in srgb, var(--line) 45%, transparent) 25%, transparent 25%),
    linear-gradient(-45deg, color-mix(in srgb, var(--line) 45%, transparent) 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, color-mix(in srgb, var(--line) 45%, transparent) 75%),
    linear-gradient(-45deg, transparent 75%, color-mix(in srgb, var(--line) 45%, transparent) 75%);
  background-size: 16px 16px;
  background-position: 0 0, 0 8px, 8px -8px, -8px 0;
}
.img-stage img {
  max-width: 100%;
  max-height: 56vh;
  object-fit: contain;
  border-radius: 4px;
  box-shadow: 0 4px 18px #0002;
}
.spin {
  animation: spin 1s linear infinite;
}
@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
