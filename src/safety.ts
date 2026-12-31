export interface DangerHit {
  reason: string
  command: string
}

const DANGER_RULES: { re: RegExp; reason: string }[] = [
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?rm\s+(?:-[a-zA-Z]*[rR][a-zA-Z]*f|-[a-zA-Z]*f[a-zA-Z]*[rR]|--recursive\s+--force)\b/, reason: '递归强制删除文件 (rm -rf)' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?(?:shutdown|reboot|poweroff|halt)\b/, reason: '服务器关机或重启操作' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?init\s+[06]\b/, reason: '切换系统运行级别导致关机/重启' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?mkfs(?:\.[a-z0-9]+)?\b/, reason: '格式化磁盘文件系统 (mkfs)' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?dd\s+.*\bof=\/dev\//, reason: '直接覆写磁盘设备 (dd of=/dev/...)' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?chmod\s+-R\s+777\s+\/(?:\s|$)/, reason: '递归修改根目录权限 (chmod -R 777 /)' },
  { re: /:\(\)\s*\{\s*:\s*\|\s*:\s*&\s*\}\s*;\s*:/, reason: 'Fork 炸弹命令' },
  { re: />\s*\/dev\/(?:sd|nvme|vd|hd)[a-z]/, reason: '重定向直接覆写块设备' },
  { re: /(?:^|[;&|]\s*)(?:sudo\s+)?(?:killall|pkill)\s+-9\b/, reason: '强制终止批量进程 (-9)' },
]

export function detectDangerousCommand(raw: string): DangerHit | null {
  const cmd = raw.trim()
  if (!cmd) return null
  for (const rule of DANGER_RULES) {
    if (rule.re.test(cmd)) {
      return { reason: rule.reason, command: cmd }
    }
  }
  return null
}

// Shell single-quote escape for safe POSIX cd / tail -f / tar commands.
export function shellQuote(path: string): string {
  return `'${path.replace(/'/g, "'\\''")}'`
}

// Inspect the rendered prompt only. Never include the user's reply in UI feedback.
export function interactivePrompt(line: string): 'secret' | 'confirm' | undefined {
  const tail = line.trimEnd().slice(-512)
  if (/(?:\b(?:password|passphrase|passcode|verification code|authentication code|one[- ]time (?:password|code)|otp|pin|access token)\b|密码|口令|验证码|动态码|密钥)[^:：\r\n]{0,180}[:：]\s*[*•]*$/i.test(tail) ||
      /\[sudo\].{0,128}[:：]\s*[*•]*$/i.test(tail)) return 'secret'
  if (/(?:\[(?:y\/(?:d\/)?n|n\/y|yes\/no|y\/n\/\?|y\/n\/o\/d\/z|y\/i\/n\/o\/d\/z)\]|\((?:yes\/no(?:\/\[fingerprint\])?|y\/n)\))\s*[:：?？]?\s*[yn]?$/i.test(tail) ||
      /(?:Do you want to continue|Is this ok|是否继续|您希望继续执行吗)\s*[?？:：]$/i.test(tail)) return 'confirm'
}
export function privateCommand(raw: string): boolean {
  return /^\s/.test(raw) || /(?:password|passwd|secret|token|api[_-]?key|access[_-]?key|mysql\s+.*-p\S|sshpass|--(?:passphrase|auth)\b|:\/\/[^/\s]+:[^/\s]+@|authorization:\s*|(?:^|\s)(?:curl\s+.*)?-u\s+\S+:\S+)/i.test(raw)
}

// Authentication and host identity failures require user intervention.
export function requiresManualLogin(message: string): boolean {
  return /MFA_REQUIRED:|密码登录失败|拒绝密钥登录|主机指纹|无法读取保存的密码|未找到已保存的密码|凭据格式|私钥口令|已阻止认证/.test(message)
}
