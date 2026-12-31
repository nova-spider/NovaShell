import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import type { Tab, Credentials } from '../model'
import { vaulted } from '../model'

// Short-lived handoff while the lazy terminal component loads. Never put secrets
// in reactive profiles, localStorage, terminal output or reconnect parameters.
const credentials = new Map<string, Credentials>()
export function stage(id: string, secret?: Credentials) {
  if (secret) credentials.set(id, secret)
  else credentials.delete(id)
}

export interface SessionLaunchOptions {
  keepaliveSec?: number
  logDir?: string
}

export function openSession(
  tab: Tab,
  cols: number,
  rows: number,
  receive: (bytes: Uint8Array, parsed: () => void) => void,
  launchOptions?: SessionLaunchOptions,
) {
  const { id, host, user, port, native, local, protocol, serialPort, baudRate, x11, x11Display, forwardAgent, jump, identity, forward, tunnels } = tab
  const isSerial = protocol === 'serial'
  const startupTunnels = native && !isSerial
    ? [
        ...(tunnels ?? []),
        ...(forward
          ? [
              {
                kind: 'local' as const,
                localPort: forward.localPort,
                remotePort: 0,
                targetHost: forward.target,
                targetPort: forward.targetPort,
              },
            ]
          : []),
      ]
    : undefined
  const output = new Channel<ArrayBuffer>()
  // Keep text and xterm's non-UTF-8 mouse reports in one ordered IPC queue.
  const queued: (string | number[])[] = []
  let closed = false
  // Match the per-frame cost in flow.rs. Batch acknowledgements after parsing,
  // so a slow renderer never queues an entire log file in WebView2.
  let credit = 0
  output.onmessage = (data) => {
    if (closed) return
    const bytes = new Uint8Array(data)
    const cost = bytes.byteLength + 1024
    receive(bytes, () => {
      if (closed) return
      credit += cost
      if (credit >= 128 * 1024) {
        const parsed = credit
        credit = 0
        void invoke('parsed', { id, credit: parsed }).catch(() => {
          credit += parsed
        })
      }
    })
  }
  const secret = credentials.get(id)
  stage(id)
  const ready = !isTauri()
    ? Promise.reject<void>(Error('请在 NovaShell 桌面客户端打开终端'))
    : isSerial
      ? invoke<void>('serial_connect', {
          id,
          portName: serialPort || host,
          baudRate: baudRate || 115200,
          output,
        })
    : native && !vaulted(tab) && !secret
      ? Promise.reject<void>(Error('请重新输入密码'))
      : invoke<void>(native ? 'direct' : 'connect', {
          id,
          host,
          user,
          port,
          cols,
          rows,
          output,
          ...(native
            ? {
                pin: secret?.pin,
                password: secret?.password,
                otp: secret?.otp,
                identity,
                jump: jump || undefined,
                tunnels: startupTunnels?.length ? startupTunnels : undefined,
                keepaliveSec: launchOptions?.keepaliveSec,
                logDir: launchOptions?.logDir || undefined,
                x11: x11 || undefined,
                x11Display: x11 ? x11Display || undefined : undefined,
                forwardAgent: forwardAgent || undefined,
              }
            : {
                options: {
                  local,
                  jump,
                  identity,
                  forward,
                  x11: x11 || undefined,
                  forwardAgent: forwardAgent || undefined,
                  logDir: launchOptions?.logDir || undefined,
                },
              }),
        })
  let pending: Promise<void> | undefined
  async function drain() {
    try {
      await ready
      while (queued.length && !closed) {
        const head = queued[0]
        // Don't split a surrogate pair between adjacent IPC messages.
        let end = 65536
        if (typeof head === 'string' && head.length > end && /[\ud800-\udbff]/.test(head[end - 1])) end++
        const data = head.length > end ? head.slice(0, end) : head
        if (head.length > end) queued[0] = head.slice(end)
        else queued.shift()
        await invoke<void>(isSerial ? 'serial_write' : native ? 'dispatch' : 'input', { id, data })
      }
    } finally {
      pending = undefined
    }
  }
  return {
    ready,
    send(data: string | Uint8Array) {
      if (closed || !data.length) return Promise.resolve()
      const tail = queued.at(-1)
      if (typeof data === 'string') {
        if (typeof tail === 'string') queued[queued.length - 1] = tail + data
        else queued.push(data)
      } else if (Array.isArray(tail) && tail.length + data.length <= 65536) {
        tail.push(...data)
      } else {
        queued.push(Array.from(data))
      }
      return (pending ??= drain())
    },
    resize(cols: number, rows: number) {
      if (isSerial) return Promise.resolve()
      return ready.then(() =>
        closed ? undefined : invoke<void>(native ? 'dispatch' : 'resize', { id, cols, rows }),
      )
    },
    close() {
      closed = true
      queued.length = 0
      if (!isTauri()) return
      const close = () => invoke<void>('close', { id }).catch(() => {})
      if (native) void close()
      void ready.then(close, () => {})
    },
  }
}
