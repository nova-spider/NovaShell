import { shallowRef } from 'vue'

export interface ConfirmOptions {
  title: string
  message: string
  detail?: string
  confirmText?: string
  cancelText?: string
  danger?: boolean
}

interface ConfirmRequest extends ConfirmOptions {
  resolve: (ok: boolean) => void
}

const current = shallowRef<ConfirmRequest>()

export function askConfirm(options: ConfirmOptions): Promise<boolean> {
  if (typeof document === 'undefined') {
    return Promise.resolve(
      typeof globalThis.confirm === 'function' ? globalThis.confirm(options.message) : true,
    )
  }
  if (current.value) current.value.resolve(false)
  return new Promise<boolean>((resolve) => {
    current.value = { ...options, resolve }
  })
}

export function useConfirmState() {
  function finish(ok: boolean) {
    const req = current.value
    current.value = undefined
    req?.resolve(ok)
  }
  return { request: current, finish }
}
