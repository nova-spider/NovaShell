import { onMounted, onUnmounted, readonly, shallowRef } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'

export interface MemoryGuardOptions {
  notify: (text: string) => void
  pollIntervalMs?: number
  backgroundTrimDelayMs?: number
}

/** Tracks NovaShell + WebView2 working-set RAM and trims idle memory automatically in background. */
export function useMemoryGuard(options: MemoryGuardOptions) {
  const { notify, pollIntervalMs = 30_000, backgroundTrimDelayMs = 30_000 } = options
  const appMemoryMb = shallowRef<number | null>(null)
  const trimmingMemory = shallowRef(false)
  let pollTimer = 0
  let hiddenTrimTimer = 0

  async function refreshMemoryStats() {
    if (!isTauri() || document.hidden) return
    try {
      const res = await invoke<{ workingSetMb: number; processCount: number }>('memory_stats')
      appMemoryMb.value = res.workingSetMb
    } catch {}
  }

  async function runMemoryTrim(manual = false) {
    if (!isTauri() || trimmingMemory.value) return
    trimmingMemory.value = true
    try {
      const report = await invoke<{
        beforeMb: number
        afterMb: number
        reclaimedMb: number
        processCount: number
      }>('trim_memory')
      appMemoryMb.value = report.afterMb
      if (manual) {
        notify(
          report.reclaimedMb > 0
            ? `内存已释放 ${report.reclaimedMb.toFixed(1)} MB（当前 ${report.afterMb.toFixed(1)} MB）`
            : `当前内存占用已最优（${report.afterMb.toFixed(1)} MB）`,
        )
      }
    } catch {} finally {
      trimmingMemory.value = false
    }
  }

  function onVisibilityChange() {
    window.clearTimeout(hiddenTrimTimer)
    if (!document.hidden) {
      void refreshMemoryStats()
    } else if (isTauri()) {
      hiddenTrimTimer = window.setTimeout(() => void runMemoryTrim(false), backgroundTrimDelayMs)
    }
  }

  onMounted(() => {
    document.addEventListener('visibilitychange', onVisibilityChange)
    if (isTauri()) {
      void refreshMemoryStats()
      pollTimer = window.setInterval(() => void refreshMemoryStats(), pollIntervalMs)
    }
  })

  onUnmounted(() => {
    document.removeEventListener('visibilitychange', onVisibilityChange)
    window.clearTimeout(hiddenTrimTimer)
    window.clearInterval(pollTimer)
  })

  return {
    appMemoryMb: readonly(appMemoryMb),
    trimmingMemory: readonly(trimmingMemory),
    refreshMemoryStats,
    runMemoryTrim,
  }
}
