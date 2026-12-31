// Web Crypto AES-256-GCM + PBKDF2-SHA256 encrypted backup & salted screen-lock PIN hashing.
const MAGIC = 'NOVASHELL-BACKUP-V1'
const ITERATIONS = 200_000

function toBase64(bytes: Uint8Array): string {
  let bin = ''
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i])
  return btoa(bin)
}

function fromBase64(b64: string): Uint8Array<ArrayBuffer> {
  const bin = atob(b64)
  const buf = new ArrayBuffer(bin.length)
  const out = new Uint8Array(buf)
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i)
  return out
}

async function deriveKey(password: string, salt: Uint8Array<ArrayBuffer>): Promise<CryptoKey> {
  const raw = new TextEncoder().encode(password)
  const baseKey = await crypto.subtle.importKey('raw', raw, 'PBKDF2', false, ['deriveKey'])
  return crypto.subtle.deriveKey(
    { name: 'PBKDF2', salt, iterations: ITERATIONS, hash: 'SHA-256' },
    baseKey,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt'],
  )
}

export async function encryptBackup(payload: unknown, password: string): Promise<string> {
  if (!password || password.length < 4) throw Error('备份密码至少需要 4 位字符')
  const salt = new Uint8Array(new ArrayBuffer(16))
  const iv = new Uint8Array(new ArrayBuffer(12))
  crypto.getRandomValues(salt)
  crypto.getRandomValues(iv)
  const key = await deriveKey(password, salt)
  const plaintext = new TextEncoder().encode(JSON.stringify(payload))
  const cipher = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, plaintext))
  return JSON.stringify(
    {
      format: MAGIC,
      kdf: 'PBKDF2-SHA256',
      iterations: ITERATIONS,
      salt: toBase64(salt),
      iv: toBase64(iv),
      data: toBase64(cipher),
    },
    null,
    2,
  )
}

export async function decryptBackup<T = unknown>(text: string, password: string): Promise<T> {
  let envelope: Record<string, unknown>
  try {
    envelope = JSON.parse(text)
  } catch {
    throw Error('备份文件格式无效')
  }
  if (
    envelope?.format !== MAGIC ||
    typeof envelope.salt !== 'string' ||
    typeof envelope.iv !== 'string' ||
    typeof envelope.data !== 'string'
  ) {
    throw Error('不是有效的 NovaShell 加密备份文件')
  }
  const salt = fromBase64(envelope.salt)
  const iv = fromBase64(envelope.iv)
  const cipher = fromBase64(envelope.data)
  const key = await deriveKey(password, salt)
  try {
    const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv }, key, cipher)
    return JSON.parse(new TextDecoder().decode(plain)) as T
  } catch {
    throw Error('备份密码错误或文件已损坏')
  }
}

export async function hashLockPin(pin: string, existingSalt?: string): Promise<{ salt: string; hash: string }> {
  const salt = existingSalt
    ? fromBase64(existingSalt)
    : (() => {
        const s = new Uint8Array(new ArrayBuffer(16))
        crypto.getRandomValues(s)
        return s
      })()
  const input = new TextEncoder().encode(pin)
  const combined = new Uint8Array(new ArrayBuffer(salt.length + input.length))
  combined.set(salt, 0)
  combined.set(input, salt.length)
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', combined))
  return { salt: toBase64(salt), hash: toBase64(digest) }
}

export async function verifyLockPin(pin: string, stored: { salt: string; hash: string }): Promise<boolean> {
  if (!stored.salt || !stored.hash) return true
  const { hash } = await hashLockPin(pin, stored.salt)
  return hash === stored.hash
}
