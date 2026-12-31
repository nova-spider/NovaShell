// Run from the project root with node --test tests/frontend.test.mjs.
import assert from 'node:assert/strict'
import test from 'node:test'
import { createServer } from 'vite'
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks'

// Use the app's TypeScript modules and Vue reactivity without listening on a
// network port. Share a single module graph so stage() and openSession() see
// the same one-time credential handoff.
async function loadModules() {
  const server = await createServer({
    configFile: false,
    server: { middlewareMode: true, watch: null, hmr: false },
    optimizeDeps: { noDiscovery: true },
  })
  try {
    return {
      updater: await server.ssrLoadModule('/src/useUpdates.ts'),
      logs: await server.ssrLoadModule('/src/logs.ts'),
      model: await server.ssrLoadModule('/src/model.ts'),
      highlight: await server.ssrLoadModule('/src/highlight.ts'),
      safety: await server.ssrLoadModule('/src/safety.ts'),
      cryptoUtil: await server.ssrLoadModule('/src/crypto.ts'),
      sessions: await server.ssrLoadModule('/src/useSessions.ts'),
      ssh: await server.ssrLoadModule('/src/api/ssh.ts'),
      transferHistory: await server.ssrLoadModule('/src/useTransferHistory.ts'),
      diffUtil: await server.ssrLoadModule('/src/diff.ts'),
      codeSyntax: await server.ssrLoadModule('/src/codeSyntax.ts'),
      configCheck: await server.ssrLoadModule('/src/configCheck.ts'),
    }
  } finally {
    await server.close()
  }
}

const { updater, logs, model, highlight, safety, cryptoUtil, sessions, ssh, transferHistory, diffUtil, codeSyntax, configCheck } = await loadModules()
const { quickTarget, endpoint, key, profile, importHosts, vaulted, localShells } = model
const { useSessions } = sessions
const host = quickTarget('alice@demo.example')

test('update interval, first run and clock changes', () => {
  const { due, day } = updater
  assert.ok(due(0, 1))
  assert.ok(!due(10, day + 9))
  assert.ok(due(10, day + 10))
  assert.ok(due(100, 10))
})

test('update channels, skip, manual retry and signature failure', async t => {
  mockDesktop(t)
  const { updates: u, checkUpdate, skip, changeChannel, download, install } = updater
  const db = new Map()
  globalThis.localStorage = {getItem: k => db.get(k) ?? null, setItem: (k,v) => db.set(k,v)}
  t.after(() => {delete globalThis.localStorage})
  let checks = 0, installs = 0, valid = false
  mockIPC((cmd,args) => {
    if (cmd === 'check_update') {
      checks++
      return {version: args.beta ? '9.0.0-beta' : '9.0.0', notes:'fixture'}
    }
    if (cmd === 'download_update' && !valid) throw Error('signature rejected')
    if (cmd === 'install_update') installs++
  })
  await checkUpdate(true)
  assert.equal(u.prompt,true)
  skip()
  await checkUpdate(true)
  assert.equal(checks,1)
  db.delete('updates.attempt.' + u.beta)
  await checkUpdate(true)
  assert.equal(u.prompt,false)
  await checkUpdate()
  assert.equal(u.phase,'available')
  const first = u.info.version
  changeChannel()
  assert.equal(u.info,undefined)
  await checkUpdate()
  assert.notEqual(first,u.info.version)
  await download()
  assert.equal(u.phase,'available')
  assert.match(u.error,/signature rejected/)
  await install()
  assert.equal(installs,0)
  valid = true
  await download()
  assert.equal(u.phase,'ready')
  assert.equal(installs,0)
  await install()
  assert.equal(installs,1)
})

function mockDesktop(t) {
  const calls = []
  globalThis.window = { crypto: globalThis.crypto }
  globalThis.isTauri = true
  mockIPC((command, args) => {
    calls.push({ command, args })
  })
  t.after(() => {
    clearMocks()
    delete globalThis.isTauri
    delete globalThis.window
  })
  return calls
}

const open = (tab) => ssh.openSession(tab, 120, 30, () => {})

test('OSC 0/2 Shell 标题路径提取兼容 Ubuntu/CentOS 提示符并拒绝非路径标题', () => {
  assert.equal(model.extractPromptPath('root@ubuntu-01: /etc/nginx'), '/etc/nginx')
  assert.equal(model.extractPromptPath('ubuntu@host:~/projects/app'), '~/projects/app')
  assert.equal(model.extractPromptPath('root@server: ~'), '~')
  assert.equal(model.extractPromptPath('[root@centos7 /var/log/nginx]'), '/var/log/nginx')
  for (const title of ['vim /etc/hosts', 'NovaShell', 'root@host: relative/dir', 'root@host: /bad\npath']) {
    assert.equal(model.extractPromptPath(title), undefined)
  }
})

test('粘贴纯文本清除 ANSI 转义、控制字符并折叠换行为单行安全文本', () => {
  assert.equal(
    model.formatPlainPaste('\x1b[32m  echo   hello\r\n\tworld \x1b[0m\n'),
    'echo hello world',
  )
  assert.equal(model.formatPlainPaste('\x1b]7;file://host/tmp\x07ls -la\n'), 'ls -la')
  assert.equal(model.formatPlainPaste('   \r\n\t  '), '')
})

test('OSC 7 只提供当前会话的绝对目录，不接收网址、控制符和无效转义', () => {
  assert.equal(model.reportedPath('file://remote/home/%E6%B5%8B%E8%AF%95%20user'), '/home/测试 user')
  assert.equal(model.reportedPath('file:///'), '/')
  for (const path of [
    'file://host/path%0Dfoo',
    'file://host/evil%',
    'file:///a%5cb',
    'http://host/home',
    '/home',
    'file:///bad?q=x',
  ]) {
    assert.equal(model.reportedPath(path), undefined)
  }
})

test('快速连接保留用户名大小写，端口边界有效，省略用户名时留空', () => {
  assert.equal(endpoint(quickTarget('  ssh Alice@demo.example:1 ')), 'Alice@demo.example:1')
  assert.equal(endpoint(quickTarget('SSH://alice@192.0.2.1:65535')), 'alice@192.0.2.1:65535')
  const target = quickTarget('demo.example')
  assert.equal(target.user, '')
  assert.equal(target.port, 22)
  assert.equal(vaulted(target), false)
  assert.equal(key(host), key(quickTarget('alice@DEMO.EXAMPLE')))
  assert.notEqual(key(host), key(quickTarget('Alice@demo.example')))
  assert.notEqual(key(host), key(quickTarget('alice@demo.example:2222')))
})

test('IPv6 的端口必须在方括号外，显示结果可再次解析', () => {
  const target = quickTarget('ssh://alice@[2001:db8::10]:2222')
  assert.equal(target.host, '2001:db8::10')
  assert.equal(target.port, 2222)
  assert.deepEqual(quickTarget(endpoint(target)), target)
  assert.equal(endpoint(quickTarget('alice@2001:db8::10')), 'alice@[2001:db8::10]:22')
  assert.equal(endpoint(quickTarget('alice@::1')), 'alice@[::1]:22')
})

test('拒绝无效 IPv6、端口、额外参数和多余的登录信息', () => {
  for (const input of [
    '',
    'alice@',
    '@host',
    'alice@a@b',
    'alice:secret@host',
    '-option',
    'ssh -p 22 alice@host',
    'alice@host/path',
    'alice@host\nsecond',
    'alice@host:0',
    'alice@host:65536',
    'alice@host:22.5',
    'alice@host:1e3',
    'alice@[abc]',
    'alice@:::',
    'alice@a:b:c',
    'alice@[2001:db8::1]:65536',
  ])
    assert.throws(() => quickTarget(input), input)
})

test('JSON 导入只保留连接元数据，不能绑定凭据、密钥、跳板或本地监听', () => {
  const unsafe = {
    ...host,
    name: '  演示\u0000主机 ',
    group: 'G'.repeat(50),
    favorite: true,
    native: true,
    saved: true,
    pin: 'mock-pin',
    password: 'mock-password',
    jump: 'proxy.example',
    identity: 'test-key',
    local: 'cmd',
    forward: { localPort: 8080, target: '127.0.0.1', targetPort: 80 },
  }
  const imported = importHosts(JSON.stringify([unsafe, { ...unsafe, user: 'bob', native: false }]))
  assert.equal(imported.length, 2)
  for (const item of imported) {
    assert.equal(item.name, '演示主机')
    assert.equal(item.group.length, 32)
    assert.equal(item.favorite, true)
    assert.equal(vaulted(item), false)
    assert.equal(item.saved, false)
    for (const prop of ['pin', 'password', 'identity', 'jump', 'local', 'forward']) {
      assert.equal(Object.hasOwn(item, prop), false, prop)
    }
  }
})

test('JSON 导入按账号、地址和端口去重，过滤无效记录', () => {
  const items = [
    host,
    { ...host, host: 'DEMO.EXAMPLE' },
    { ...host, port: 2222 },
    { ...host, user: 'bob' },
    null,
    'host',
    { ...host, port: '22' },
    { ...host, port: -1 },
    { ...host, user: '' },
    { ...host, host: '-bad' },
    { ...host, user: 'bad user' },
  ]
  assert.deepEqual(importHosts(JSON.stringify(items)).map(key).sort(), [
    'alice@demo.example:22',
    'alice@demo.example:2222',
    'bob@demo.example:22',
  ])
  assert.throws(() => importHosts('[{'), SyntaxError)
})

test('OpenSSH 仅导入明确的 Host，忽略通配符、Match、命令和未支持的选项', () => {
  const items = importHosts(
    [
      'Host *',
      ' User wildcard',
      'Host web',
      ' HostName = demo.example # first value wins',
      ' HostName other.example',
      ' User Alice',
      ' Port=2222',
      ' IdentityFile ignored-key',
      ' ProxyJump ignored',
      ' ProxyCommand ignored',
      ' Include ignored.conf',
      ' LocalCommand ignored',
      'Match all',
      ' User not-imported',
      ' Hostname not-imported',
      'host one two !excluded *.invalid',
      ' user bob',
      'Host incomplete',
      'Host invalid',
      ' User carol',
      ' Port 70000',
    ].join('\r\n'),
  )
  assert.deepEqual(items.map(endpoint), ['Alice@demo.example:2222', 'bob@one:22', 'bob@two:22'])
  assert.deepEqual(
    items.map((item) => item.name),
    ['web', 'one', 'two'],
  )
  for (const item of items) {
    assert.equal(item.native, false)
    assert.equal(item.group, 'OpenSSH')
    assert.equal(item.identity, undefined)
    assert.equal(item.jump, undefined)
  }
})

test('受信任的本机配置可还原连接选项，但明文凭据不进入主机对象', () => {
  const options = {
    identity: 'key-path',
    jump: 'jump.example',
    forward: {
      localPort: 8080,
      target: '127.0.0.1',
      targetPort: 80,
    },
  }
  const saved = profile({ ...host, ...options, native: false, password: 'fake', pin: 'fake' }, true)
  assert.equal(saved.identity, options.identity)
  assert.equal(saved.jump, options.jump)
  assert.deepEqual(saved.forward, options.forward)
  assert.equal(saved.password, undefined)
  assert.equal(saved.pin, undefined)
  assert.equal(vaulted(profile({ ...host, native: true, saved: true }, true)), true)
  assert.equal(profile({ ...saved, forward: { ...options.forward, localPort: 0 } }, true).forward, undefined)
})

test('分屏交换焦点、切换主会话、回到主页和循环切换', () => {
  const s = useSessions()
  for (const shell of localShells) s.start(shell)
  const [a, b, c] = s.tabs.value
  const visible = () => s.tabs.value.filter(s.visible).map((t) => t.slot)
  s.split(a.slot, true)
  assert.equal(s.vertical.value, true)
  assert.deepEqual(visible(), [a.slot, c.slot])
  s.activate(a.slot)
  assert.equal(s.current.value.slot, a.slot)
  assert.equal(s.companion.value, c.slot)
  s.activate(b.slot)
  assert.deepEqual(visible(), [b.slot, c.slot])
  s.split(a.slot, false)
  assert.equal(s.vertical.value, false)
  assert.deepEqual(visible(), [a.slot, b.slot])
  s.activate('')
  assert.equal(s.companion.value, '')
  assert.deepEqual(visible(), [])
  s.cycle(-1)
  assert.equal(s.active.value, c.slot)
  s.cycle(1)
  assert.equal(s.active.value, '')
})

test('关闭活动窗格时副窗格接管，关闭副窗格不改变主会话', () => {
  const s = useSessions()
  for (const shell of localShells) s.start(shell)
  const [a, b, c] = s.tabs.value
  s.split(a.slot, true)
  s.close(c.slot, false)
  assert.equal(s.active.value, a.slot)
  assert.equal(s.companion.value, '')
  s.split(b.slot, false)
  s.close(b.slot, false)
  assert.equal(s.active.value, a.slot)
  assert.equal(s.companion.value, '')
  s.close(a.slot, false)
  assert.equal(s.current.value, undefined)
  assert.equal(s.active.value, '')
})

test('从单窗格切回工作台会清理分屏状态', () => {
  const s = useSessions()
  s.start(localShells[0])
  s.activate('')
  assert.equal(s.companion.value, '')
})

test('原生私钥保留本机路径，口令只交付一次，导出不包含身份信息', async (t) => {
  const calls = mockDesktop(t)
  const auth = { pin: 'mock-pin', password: 'mock-passphrase' }
  const h = profile({ ...host, identity: 'my-test-key', saved: true, ...auth }, true)
  assert.equal(h.identity, 'my-test-key')
  assert.equal(vaulted(h), false)
  assert.doesNotMatch(JSON.stringify(h), /mock-pin|mock-passphrase/)
  assert.equal(profile(h).identity, undefined)
  const s = useSessions()
  s.start(h, auth)
  await open(s.current.value).ready
  assert.equal(calls[0].command, 'direct')
  assert.equal(calls[0].args.identity, 'my-test-key')
  assert.equal(calls[0].args.password, auth.password)
  await assert.rejects(open(s.current.value).ready, /重新输入密码/)
})

test('已关闭的窗格不能重新激活或设为分屏目标', () => {
  const s = useSessions()
  s.start(host)
  const a = s.active.value
  s.start(host)
  const b = s.active.value
  s.close(a, false)
  s.activate(a)
  assert.equal(s.active.value, b)
  s.split(a, true)
  assert.equal(s.companion.value, '')
  s.close(b, false)
  assert.equal(s.active.value, '')
})

test('重连保留窗格和焦点，丢弃旧身份文件、转发参数和过期状态事件', () => {
  const s = useSessions()
  s.start({
    ...host,
    native: false,
    identity: 'old-key',
    jump: 'old-jump',
    forward: { localPort: 8080, target: '127.0.0.1', targetPort: 80 },
  })
  const { slot, id } = s.current.value
  s.status(id, 'ended')
  s.start({ ...host, native: false }, undefined, slot)
  s.status(id, 'ready')
  const retried = s.current.value
  assert.equal(s.tabs.value.length, 1)
  assert.equal(retried.slot, slot)
  assert.notEqual(retried.id, id)
  assert.equal(retried.state, 'starting')
  for (const prop of ['identity', 'jump', 'forward']) assert.equal(retried[prop], undefined)
})

test('一次性凭据按会话隔离，按相反顺序打开同一主机也不会互串', async (t) => {
  const calls = mockDesktop(t)
  const s = useSessions()
  s.start(host, { pin: 'mock-pin-A', password: 'mock-password-A' })
  s.start(host, { pin: 'mock-pin-B', password: 'mock-password-B' })
  const [a, b] = s.tabs.value
  assert.doesNotMatch(JSON.stringify(s.tabs.value), /mock-pin|mock-password|password/)
  await open(b).ready
  await open(a).ready
  await assert.rejects(open(a).ready, /重新输入密码/)
  assert.deepEqual(
    calls.map(({ command, args }) => [command, args.id, args.pin, args.password]),
    [
      ['direct', b.id, 'mock-pin-B', 'mock-password-B'],
      ['direct', a.id, 'mock-pin-A', 'mock-password-A'],
    ],
  )
})

test('重连与关闭清理尚未交付的凭据，取消关闭不会丢失凭据', async (t) => {
  const calls = mockDesktop(t)
  const s = useSessions()
  const secret = { pin: 'mock-pin', password: 'mock-password' }
  s.start(host, secret)
  const old = { ...s.current.value }
  s.start(host, secret, old.slot)
  await assert.rejects(open(old).ready, /重新输入密码/)
  const retried = s.current.value
  globalThis.confirm = () => false
  t.after(() => {
    delete globalThis.confirm
  })
  s.close(retried.slot, true)
  assert.equal(s.tabs.value.length, 1)
  await open(retried).ready
  s.start(host, secret)
  const closed = s.current.value
  s.status(closed.id, 'ended')
  s.close(closed.slot, true)
  assert.equal(s.tabs.value.length, 1)
  await assert.rejects(open(closed).ready, /重新输入密码/)
  assert.equal(calls.length, 1)
})

test('本地终端和 Windows OpenSSH 不接收原生 SSH 密码', async (t) => {
  const calls = mockDesktop(t)
  const s = useSessions()
  for (const target of [localShells[0], { ...host, native: false }]) {
    s.start(target, { pin: 'mock-pin', password: 'mock-password' })
    await open(s.current.value).ready
  }
  assert.deepEqual(
    calls.map((call) => call.command),
    ['connect', 'connect'],
  )
  assert.doesNotMatch(JSON.stringify(calls), /mock-pin|mock-password|password/)
})

test('长文本输入按序交付，分片边界保留完整的 Unicode 字符', async (t) => {
  const calls = mockDesktop(t)
  const s = useSessions()
  s.start(localShells[0])
  const session = open(s.current.value)
  const paste = 'a'.repeat(65535) + '🌏' + '文'.repeat(65536)
  await Promise.all([session.send(paste), session.send('尾部')])
  const chunks = calls.filter((c) => c.command === 'input').map((c) => c.args.data)
  assert.ok(chunks.length > 1)
  assert.equal(chunks.join(''), paste + '尾部')
  for (const chunk of chunks) assert.equal(Buffer.from(chunk).toString(), chunk)
})

test('SSH 两种引擎都按输入顺序发送文本和旧式鼠标坐标字节', async (t) => {
  const calls = mockDesktop(t)
  const wheel = Uint8Array.of(27, 91, 77, 96, 152, 40) // xterm 第 120 列，第 8 行
  for (const native of [true, false]) {
    const s = useSessions()
    s.start({ ...host, native, saved: true })
    const session = open(s.current.value)
    await Promise.all([session.send('汉'), session.send(wheel), session.send('i')])
    const writes = calls.filter((c) => c.command === (native ? 'dispatch' : 'input'))
    assert.deepEqual(writes.map((c) => c.args.data), ['汉', [...wheel], 'i'])
    session.close()
  }
})

test('会话启动中关闭，丢弃待发文本和后续输入', async (t) => {
  const calls = mockDesktop(t)
  const s = useSessions()
  s.start(localShells[0])
  const session = open(s.current.value)
  const pending = session.send('待发送')
  session.close()
  await pending
  await session.send('已关闭')
  assert.deepEqual(
    calls.map((c) => c.command),
    ['connect', 'close'],
  )
})

test('终端日志高亮仅着色未着色的文本，绝不破坏已有 ANSI 序列', () => {
  const plain = '2026-12-30 ERROR connection to 192.168.1.10:8080 FAILED; WARN retry; READY'
  const out = highlight.highlightTerminalOutput(plain)
  assert.ok(out.includes('\x1b[1;31mERROR\x1b[0m'))
  assert.ok(out.includes('\x1b[36m192.168.1.10:8080\x1b[0m'))
  assert.ok(out.includes('\x1b[1;33mWARN\x1b[0m'))
  assert.ok(out.includes('\x1b[1;32mREADY\x1b[0m'))

  const colored = '\x1b[32mERROR inside green prompt\x1b[0m plain ERROR'
  const out2 = highlight.highlightTerminalOutput(colored)
  assert.ok(out2.startsWith('\x1b[32mERROR inside green prompt\x1b[0m'))
  assert.ok(out2.endsWith('plain \x1b[1;31mERROR\x1b[0m'))
})

test('多窗格四分屏支持 2x2 网格、移出窗格与关闭回收', () => {
  const s = useSessions()
  for (const shell of localShells) s.start(shell)
  s.start(host)
  const [a, b, c, d] = s.tabs.value
  const visible = () => s.tabs.value.filter(s.visible).map((t) => t.slot)
  assert.equal(s.toggleGrid(), true)
  assert.equal(s.isGrid.value, true)
  assert.equal(visible().length, 4)
  s.activate(b.slot)
  assert.equal(s.active.value, b.slot)
  assert.equal(s.isGrid.value, true)
  s.removeFromGrid(b.slot)
  assert.equal(visible().length, 3)
  assert.ok(!visible().includes(b.slot))
  s.close(d.slot, false)
  assert.equal(visible().length, 2)
  s.toggleGrid()
  assert.equal(s.isGrid.value, false)
  assert.equal(visible().length, 1)
})

test('受信任原生主机保留跳板机与隧道配置，不可信导入依然剥离', () => {
  const raw = {
    ...host,
    native: true,
    jump: 'ops@bastion:2222',
    tunnels: [
      { kind: 'local', localPort: 8080, remotePort: 0, targetHost: '127.0.0.1', targetPort: 80 },
      { kind: 'socks5', localPort: 1080, remotePort: 0, targetHost: '', targetPort: 0 },
    ],
  }
  const trusted = profile(raw, true)
  assert.equal(trusted.jump, 'ops@bastion:2222')
  assert.equal(trusted.tunnels.length, 2)
  const untrusted = profile(raw, false)
  assert.equal(untrusted.jump, undefined)
  assert.equal(untrusted.tunnels, undefined)
})

test('生产高危命令检测与安全 Shell 单引号转义', () => {
  assert.ok(safety.detectDangerousCommand('rm -rf /var/www'))
  assert.ok(safety.detectDangerousCommand('sudo reboot'))
  assert.ok(safety.detectDangerousCommand('dd if=/dev/zero of=/dev/sda'))
  assert.ok(safety.detectDangerousCommand('chmod -R 777 /'))
  assert.equal(safety.detectDangerousCommand('ls -la /var/log'), null)
  assert.equal(safety.detectDangerousCommand('systemctl status nginx'), null)
  assert.equal(safety.shellQuote("/mnt/it's a dir"), "'/mnt/it'\\''s a dir'")
})

test('AES-256-GCM 加密迁移包加解密与锁屏口令哈希校验', async () => {
  const payload = { hosts: [{ host: '10.0.0.1', user: 'root', port: 22, env: 'prod' }], groups: ['生产'] }
  const encrypted = await cryptoUtil.encryptBackup(payload, 'Nova2026!')
  assert.ok(!encrypted.includes('10.0.0.1'))
  const restored = await cryptoUtil.decryptBackup(encrypted, 'Nova2026!')
  assert.deepEqual(restored, payload)
  await assert.rejects(() => cryptoUtil.decryptBackup(encrypted, 'WrongPass'), /密码错误/)

  const hashed = await cryptoUtil.hashLockPin('2468')
  assert.equal(await cryptoUtil.verifyLockPin('2468', hashed), true)
  assert.equal(await cryptoUtil.verifyLockPin('0000', hashed), false)
})

test('快捷命令变量模板提取替换与标签页拖拽排序', () => {
  assert.deepEqual(model.extractTemplateVars('systemctl {{action}} {{service}} && echo {{service}}'), [
    'action',
    'service',
  ])
  assert.equal(
    model.fillTemplateVars('systemctl {{action}} {{service}}', { action: 'restart', service: 'nginx\n' }),
    'systemctl restart nginx',
  )
  const s = useSessions()
  for (const shell of localShells) s.start(shell)
  const [a, b, c] = s.tabs.value.map((t) => t.slot)
  s.reorder(c, a)
  assert.deepEqual(
    s.tabs.value.map((t) => t.slot),
    [c, a, b],
  )
  s.moveStep(c, 1)
  assert.deepEqual(
    s.tabs.value.map((t) => t.slot),
    [a, c, b],
  )
  assert.equal(profile({ ...host, env: 'prod' }, false).env, 'prod')
})

test('主机备注字段与快捷键格式化规范（须含修饰键）', () => {
  const noted = profile({ ...host, note: '核心支付网关 · 谨慎操作' }, false)
  assert.equal(noted.note, '核心支付网关 · 谨慎操作')
  assert.equal(profile({ ...host, note: '   ' }, false).note, undefined)

  assert.ok(model.defaultShortcutDefs.length >= 6)
  assert.equal(
    model.formatKeyEvent({ code: 'KeyP', ctrlKey: true, shiftKey: true, altKey: false }),
    'Ctrl+Shift+P',
  )
  assert.equal(
    model.formatKeyEvent({ code: 'Digit4', ctrlKey: true, shiftKey: true, altKey: false }),
    'Ctrl+Shift+4',
  )
  assert.equal(
    model.formatKeyEvent({ code: 'KeyK', ctrlKey: true, shiftKey: false, altKey: false }),
    'Ctrl+K',
  )
  assert.equal(
    model.formatKeyEvent({ code: 'ControlLeft', ctrlKey: true, shiftKey: false, altKey: false }),
    '',
  )
})

test('支持直接导入 HexHub 导出 JSON，过滤非 Linux SSH 资产并保留分组/环境/备注', () => {
  const hexhub = JSON.stringify({
    name: 'HexHub-Asset-Config',
    version: 4,
    data: [
      {
        id: '1',
        type: 2,
        dirPath: '/核心集群/生产',
        name: '知识库节点',
        description: '主业务节点',
        data: {
          host: '10.10.0.11',
          port: 2222,
          user: 'ops',
          password: 'ENCRYPTED_BASE64_CIPHERTEXT==',
          env: 'prod',
          description: '主业务节点',
        },
      },
      {
        id: '2',
        type: 3,
        dirPath: '/',
        name: 'MySQL 应被过滤',
        data: { host: '10.10.0.12', port: 3306, user: 'root' },
      },
      {
        id: '3',
        type: 2,
        dirPath: '/',
        name: '默认用户节点',
        data: { host: '10.10.0.13', port: 22, env: 'dev' },
      },
    ],
  })
  const report = model.importHostsDetailed(hexhub)
  assert.equal(report.format, 'hexhub')
  assert.equal(report.skippedNonSsh, 1)
  assert.equal(report.hasEncryptedPasswords, true)
  assert.equal(report.hosts.length, 2)
  assert.equal(report.hosts[0].name, '知识库节点')
  assert.equal(report.hosts[0].group, '核心集群/生产')
  assert.equal(report.hosts[0].note, '主业务节点')
  assert.equal(report.hosts[0].env, 'prod')
  assert.equal(report.hosts[0].native, true)
  assert.equal(report.hosts[0].saved, false)
  assert.equal(report.hosts[1].user, 'root')
  assert.equal(report.hosts[1].env, 'dev')

  // Round-trip HexHub export -> import
  const exported = model.exportHexHubJson(report.hosts)
  const roundTrip = model.importHostsDetailed(exported)
  assert.equal(roundTrip.format, 'hexhub')
  assert.equal(roundTrip.hosts.length, 2)
  assert.equal(roundTrip.hosts[0].group, '核心集群/生产')
})

test('支持直接导入 FinalShell 多种导出格式（含目录树、folder_list/conn_list 与单文件）并过滤 RDP', () => {
  const fsGrouped = JSON.stringify({
    folder_list: [
      { id: 'f1', parent_id: '0', name: '华东机房', type: 'folder' },
      { id: 'f2', parent_id: 'f1', name: '网关', type: 'folder' },
    ],
    conn_list: [
      {
        id: 'c1',
        parent_id: 'f2',
        name: 'Nginx 入口',
        host: '10.20.0.1',
        port: 22,
        user_name: 'ubuntu',
        password: 'FS_ENCRYPTED_VALUE',
        remark: '公网入口机',
        type: 'ssh',
      },
      {
        id: 'c2',
        parent_id: 'f1',
        name: 'Windows RDP 过滤',
        host: '10.20.0.2',
        port: 3389,
        user_name: 'Administrator',
        type: 'rdp',
        connection_type: 2,
      },
    ],
  })
  const r1 = model.importHostsDetailed(fsGrouped)
  assert.equal(r1.format, 'finalshell')
  assert.equal(r1.hosts.length, 1)
  assert.equal(r1.skippedNonSsh, 1)
  assert.equal(r1.hasEncryptedPasswords, true)
  assert.equal(r1.hosts[0].group, '华东机房/网关')
  assert.equal(r1.hosts[0].user, 'ubuntu')
  assert.equal(r1.hosts[0].note, '公网入口机')
  assert.equal(r1.hosts[0].native, true)

  const fsSingle = JSON.stringify({
    id: 'single-1',
    name: '测试机',
    host: '10.20.0.9',
    port: 2200,
    user_name: 'deploy',
    connection_type: 1,
    remark: '单文件导入',
  })
  const r2 = model.importHostsDetailed(fsSingle)
  assert.equal(r2.format, 'finalshell')
  assert.equal(r2.hosts.length, 1)
  assert.equal(r2.hosts[0].port, 2200)
  assert.equal(r2.hosts[0].user, 'deploy')
  assert.equal(r2.hosts[0].note, '单文件导入')
})

test('传输历史记录增删过滤与剩余时间/耗时格式化', () => {
  const { transferHistory: historyRef } = transferHistory.useTransferHistory()
  transferHistory.clearTransferHistory()
  const dl = transferHistory.addTransferRecord({
    direction: 'download',
    hostKey: 'ops@10.0.0.1:22',
    name: 'release.tar.gz',
    remotePath: '/opt/release.tar.gz',
    localPath: 'C:\\Downloads\\release.tar.gz',
    size: 10 * 1024 * 1024,
    files: 1,
    status: 'done',
    durationMs: 2450,
  })
  transferHistory.addTransferRecord({
    direction: 'upload',
    hostKey: 'ops@10.0.0.2:22',
    name: 'app.jar',
    remotePath: '/srv/app',
    size: 5 * 1024 * 1024,
    files: 1,
    status: 'done',
    durationMs: 850,
  })
  assert.equal(historyRef.value.length, 2)
  transferHistory.clearTransferHistory('upload')
  assert.equal(historyRef.value.length, 1)
  assert.equal(historyRef.value[0].id, dl.id)
  transferHistory.removeTransferRecord(dl.id)
  assert.equal(historyRef.value.length, 0)

  assert.equal(transferHistory.formatDuration(450), '450ms')
  assert.equal(transferHistory.formatDuration(2450), '2.5s')
  assert.equal(transferHistory.formatDuration(125000), '2m 5s')
  assert.equal(transferHistory.formatEta(5000, 1000), '剩余约 5s')
  assert.equal(transferHistory.formatEta(125000, 1000), '剩余约 2m 5s')
  assert.equal(transferHistory.formatEta(0, 1000), '')
})

test('远端配置文件行级 Diff 计算与统一补丁输出', () => {
  const res = diffUtil.computeLineDiff('worker_processes 2;\nlisten 80;\nkeepalive 65;', 'worker_processes auto;\nlisten 80;\nlisten 443 ssl;\nkeepalive 65;')
  assert.equal(res.added, 2)
  assert.equal(res.removed, 1)
  assert.equal(res.unchanged, 2)
  const patch = diffUtil.formatUnifiedDiff('nginx.conf.bak', 'nginx.conf', res)
  assert.ok(patch.includes('-worker_processes 2;'))
  assert.ok(patch.includes('+worker_processes auto;'))
  assert.ok(patch.includes('+listen 443 ssl;'))
})

test('terminal recognizes interactive authentication and package confirmations', () => {
  for(const prompt of ['[sudo] password for dev: ', '[sudo] dev 的密码：', 'Password: ', 'Enter passphrase for key /tmp/test:', '验证码：', 'OTP: '])
    assert.equal(safety.interactivePrompt(prompt),'secret',prompt)
  for(const prompt of ['Do you want to continue? [Y/n] ', 'Is this ok [y/d/N]: ', '确定吗？[y/N]', 'Continue? (yes/no)'])
    assert.equal(safety.interactivePrompt(prompt),'confirm',prompt)
  for(const line of ['user@host:~$ ','# sudo apt install nginx','Password: OK', 'Installing: 40%'])
    assert.equal(safety.interactivePrompt(line),undefined,line)
  for(const cmd of [' echo hidden','curl -u user:example test','export API_KEY=placeholder','mysql -psecret','git clone https://user:example@host/repo'])
    assert.equal(safety.privateCommand(cmd),true,cmd)
  assert.equal(safety.privateCommand('sudo apt install nginx'),false)
})

test('authentication failures need intervention while network failures can retry', () => {
  for (const reason of ['MFA_REQUIRED:OTP', '密码登录失败。', '主机指纹不一致', '服务器拒绝密钥登录', '无法读取保存的密码，请重新设置'])
    assert.equal(safety.requiresManualLogin(reason), true, reason)
  for (const reason of ['连接超时', '登录超时', '连接中断'])
    assert.equal(safety.requiresManualLogin(reason), false, reason)
})

test('long shell prompt leaves editing space and preserves cursor position', () => {
  const prompt = 'root@cloud-host:/mnt/ext/projects/customs/customs-server/custom-1.0.2-SNAPSHOT# '
  const view = model.longPrompt
  assert.deepEqual(view(prompt + 'git ', 'status', 92), { before: 'git ', after: 'status' })
  assert.deepEqual(view(prompt, '', 64), { before: '', after: '' })
  assert.deepEqual(view('[user@server /文档/带 空格/项目/备份]$ pwd', '', 55), { before: 'pwd', after: '' })
  assert.equal(view(prompt, '', 180), undefined)
  assert.equal(view('me@dev:~$ ls', '', 100), undefined)
  assert.equal(view('[sudo] password for root: ', '', 32), undefined)
  assert.equal(view('root@host:/var/log/long/path', '', 24), undefined)
})

test('Spring Boot log focus retains SQL, timestamps, levels and unrecognized lines', () => {
  const prefix = '2026-12-31T09:31:02.264+08:00 DEBUG 2563822 --- [case-management] [ scheduling-1] c.w.b.Mapper    : '
  const sql = "==> Preparing: SELECT id, 'A:B' FROM jobs WHERE state = 'READY'"
  assert.equal(logs.focusLog(prefix + sql), '09:31:02.264 DEBUG  ' + sql)
  assert.equal(logs.focusLog(prefix + '<==     Total: 0'), '09:31:02.264 DEBUG  <==     Total: 0')
  assert.equal(logs.focusLog('2025-10-25 12:30:10.003  INFO 82 --- [ main] com.app.App : Started in 3s'), '12:30:10.003 INFO  Started in 3s')
  for (const line of ['  at java.lang.Thread.run(Thread.java:1)', 'Caused by: bad address', sql, 'root@dev:/var# tail -f log', '{"message":"INFO: test"}'])
    assert.equal(logs.focusLog(line),line)
})

test('only foreground tail follow commands open the reader', () => {
  for (const cmd of ['tail -f output.log', ' tail -F nohup.out ', "tail -n 100 -f '/var/my file.log'", 'tail -fn200 app.log', 'tail -100f x', 'sudo /usr/bin/tail --follow=name app.log', 'tail -f a | grep ERROR'])
    assert.equal(logs.logCommand(cmd) === 'follow', true, cmd)
  for (const cmd of ['tail -n 100 app.log', 'echo tail -f foo', "tail '-f' foo", 'tail -- -f', 'tail -f x &', 'tail -f x > save', 'tail -f x | less', 'tail -f x; vim a', 'tail -f', 'tail -f x --help'])
    assert.equal(logs.logCommand(cmd) === 'follow', false, cmd)
})

test('log colors recognize six levels, WARNING and explicit JSON severity', () => {
  for (const level of logs.logLevels)
    assert.equal(logs.logSeverity('12:34:56 [' + level.toLowerCase() + '] test').level, level)
  assert.equal(logs.logSeverity('WARNING: out of space').level, 'WARN')
  assert.equal(logs.logSeverity('INFO retry on ERROR').level, 'INFO')
  assert.equal(logs.logSeverity('{"message":"ERROR","level":"debug"}').level, 'DEBUG')
  assert.equal(logs.logSeverity('error_code Information DEBUGGING'), undefined)
})
test('keyword hits are literal, case insensitive and preserve log text and levels', () => {
  const line = 'ERROR <b>中文[x].*X</b> 中文[x].*x'
  const parts = logs.logParts(line, logs.keywordPattern('中文[x].*x'), {remaining: 20})
  assert.equal(parts.map(p => p.text).join(''),line)
  assert.equal(parts.filter(p => p.hit).length,2)
  assert.equal(parts[0].level,'ERROR')
  const overlapping = logs.logParts('WARN timeout',logs.keywordPattern('arn t'),{remaining:1})
  assert.equal(overlapping.filter(p => p.hit).map(p=>p.text).join(''),'ARN t')
  assert.equal(overlapping.filter(p=>p.level).map(p=>p.text).join(''),'WARN')
  const limited = logs.logParts('xxxx',logs.keywordPattern('x'),{remaining:2})
  assert.equal(limited.map(p=>p.text).join(''),'xxxx')
  assert.equal(limited.filter(p=>p.hit).length,2)
})

test('distinguish snapshots, streams and unrelated commands', () => {
  for (const line of ['docker logs web','docker compose -f dev.yml logs api','kubectl -n prod logs pod','journalctl -u web --no-pager','podman logs web','pm2 logs --nostream'])
    assert.equal(logs.logCommand(line), 'snapshot', line)
  for (const line of ['sudo docker logs -f web','docker-compose logs --follow','kubectl logs -f pod','docker service logs -f web','journalctl -fu web','pm2 logs'])
    assert.equal(logs.logCommand(line), 'follow', line)
  for (const line of ['docker exec web logs','docker logs web > output','echo docker logs','journalctl --vacuum-size=1G','docker logs -f a &'])
    assert.equal(logs.logCommand(line), undefined, line)
  for (const line of ['rm file','sudo rm -rf folder','cd /tmp && /bin/rm a','mv one two','mkdir -p dir'])
    assert.ok(logs.changesDirectoryContents(line))
  for (const line of ['echo rm a', "echo 'x; rm a'",'docker logs rm'])
    assert.ok(!logs.changesDirectoryContents(line))
})

test('multi-keyword hits are literal, distinct and stable across edits', () => {
  const pattern = logs.keywordPattern('time, Timeout， 中文短语, TIME , slow query, ID.42')
  assert.equal(pattern.terms.length, 5)
  assert.ok(pattern.matches('database SLOW QUERY'))
  assert.ok(!pattern.matches('id-42'))
  const raw = 'ERROR TIMEOUT 中文短语 ID.42 time'
  const parts = logs.logParts(raw,pattern,{remaining: 100})
  assert.equal(parts.map(p=>p.text).join(''),raw)
  assert.deepEqual(parts.filter(p=>p.hit).map(p=>[p.text,p.hit]),[['TIMEOUT',2],['中文短语',3],['ID.42',5],['time',1]])
  const next = logs.keywordPattern('ID.42,中文短语, other',pattern.terms)
  assert.deepEqual(next.terms.map(t=>t.color),[5,3,1])
  assert.ok(logs.keywordPattern('a\\,b, other').matches('a,b'))
  assert.ok(!logs.keywordPattern('a\\,b, other').matches('a'))
  assert.equal(logs.keywordPattern(',, ， ').regex,undefined)
  assert.ok(logs.keywordPattern('1,2,3,4,5,6,7,8,9').limited)
})

test('历史对比保留上下文、空行和独立行号，替换行按块对齐', () => {
  const before = 'server:\n  port: 80\n  old: true\n\nend'
  const after = 'server:\n  port: 90\n\nend\nnew'
  const { lines, changes } = diffUtil.alignDiff(diffUtil.computeLineDiff(before, after).rows)
  assert.deepEqual(changes, [1, 5])
  assert.deepEqual(lines.map(r => [r.left?.leftLine, r.right?.rightLine]), [[1,1],[2,2],[3,undefined],[4,3],[5,4],[undefined,5]])
  assert.deepEqual(diffUtil.changedSpan('  port: 80', '  port: 90'), { start: 8, end: 1 })
  assert.equal(lines[3].right.text, '')
})

test('长文件两端发生修改时，中间的未改行仍可逐行查看', () => {
  const body = Array.from({length: 4200}, (_, i) => 'line ' + i).join('\n')
  const before = 'old\n' + body + '\nold'
  const after = 'new\n' + body + '\nnew'
  const { lines, changes } = diffUtil.alignDiff(diffUtil.computeLineDiff(before, after).rows)
  assert.deepEqual(changes, [0,4201])
  assert.equal(lines[2100].left.kind, 'same')
  assert.equal(lines.map(r => r.left.text).join('\n'), before)
  assert.equal(lines.map(r => r.right.text).join('\n'), after)
})

test('codeSyntax 自动识别语言、分词高亮并计算花括号与 YAML 缩进折叠块', () => {
  assert.equal(codeSyntax.detectLanguage('nginx.conf'), 'conf')
  assert.equal(codeSyntax.detectLanguage('docker-compose.yml'), 'yaml')
  assert.equal(codeSyntax.detectLanguage('deploy.sh'), 'shell')
  assert.equal(codeSyntax.detectLanguage('main.rs'), 'rust')
  assert.equal(codeSyntax.detectLanguage('query.sql'), 'sql')

  const jsonTokens = codeSyntax.tokenizeLine('  "port": 8080, // comment', 'json')
  assert.ok(jsonTokens.some((t) => t.kind === 'string' && t.text === '"port"'))
  assert.ok(jsonTokens.some((t) => t.kind === 'number' && t.text === '8080'))
  assert.ok(jsonTokens.some((t) => t.kind === 'comment'))

  const braceLines = ['server {', '  listen 80;', '  location / {', '    return 200;', '  }', '}']
  const braceRegions = codeSyntax.computeFoldRegions(braceLines, 'conf')
  assert.equal(braceRegions.get(0), 5)
  assert.equal(braceRegions.get(2), 4)

  const yamlLines = ['services:', '  web:', '    image: nginx', '    ports:', '      - "80:80"', 'volumes:']
  const yamlRegions = codeSyntax.computeFoldRegions(yamlLines, 'yaml')
  assert.equal(yamlRegions.get(0), 4)
  assert.equal(yamlRegions.get(1), 4)
  assert.equal(yamlRegions.get(3), 4)
})

test('多协议主机模型支持 SSH+X11、RDP 与串口 COM，并拒绝非法端口', () => {
  const sshX11 = profile({ host: '10.0.0.5', user: 'ops', port: 22, native: true, x11: true, x11Display: '127.0.0.1:0.0' }, true)
  assert.equal(sshX11?.x11, true)
  assert.equal(sshX11?.x11Display, '127.0.0.1:0.0')

  const rdp = profile({ host: '10.0.0.8', user: 'Administrator', port: 3389, protocol: 'rdp', rdpFullscreen: true }, true)
  assert.equal(rdp?.protocol, 'rdp')
  assert.equal(rdp?.rdpFullscreen, true)
  assert.equal(endpoint(rdp), 'rdp://Administrator@10.0.0.8:3389')

  const serial = profile({ host: 'com3', user: '', port: 1, protocol: 'serial', serialPort: 'com3', baudRate: 115200 }, true)
  assert.equal(serial?.protocol, 'serial')
  assert.equal(serial?.serialPort, 'COM3')
  assert.equal(endpoint(serial), 'serial://COM3@115200')

  assert.equal(profile({ host: 'COM999', protocol: 'serial', serialPort: 'COM999', baudRate: 115200 }, true), null)
})

test('支持 MobaXterm、Xshell 与 OpenSSH (ProxyJump/ForwardAgent) 导入及自动隧道预设', () => {
  const mobaText = [
    '[Bookmarks]',
    'SubRep=生产集群',
    'ImgNum=41',
    'web-01=#109#0%10.1.2.3%2222%deploy%%-1%-1%%%%%0%0%0%%%-1%0%0%0%%1080%%0%0%1#MobaFont',
    'win-rdp=#91#4%10.1.2.9%3389%Administrator',
  ].join('\n')
  const mobaReport = model.importHostsDetailed(mobaText)
  assert.equal(mobaReport.format, 'mobaxterm')
  assert.equal(mobaReport.hosts.length, 1)
  assert.equal(mobaReport.skippedNonSsh, 1)
  assert.equal(mobaReport.hosts[0].group, '生产集群')
  assert.equal(mobaReport.hosts[0].port, 2222)
  assert.equal(mobaReport.hosts[0].user, 'deploy')

  const xshText = [
    '[SessionInfo]',
    'Description=核心网关',
    '[CONNECTION]',
    'Host=10.2.3.4',
    'Port=2200',
    'Protocol=SSH',
    '[CONNECTION:AUTHENTICATION]',
    'UserName=ops',
  ].join('\n')
  const xshReport = model.importHostsDetailed(xshText)
  assert.equal(xshReport.format, 'xshell')
  assert.equal(xshReport.hosts.length, 1)
  assert.equal(xshReport.hosts[0].note, '核心网关')
  assert.equal(xshReport.hosts[0].port, 2200)

  const sshCfg = [
    'Host app-prod',
    '  HostName 10.9.8.7',
    '  User sre',
    '  Port 2202',
    '  ProxyJump jump@bastion.internal:22',
    '  ForwardAgent yes',
  ].join('\n')
  const sshReport = model.importHostsDetailed(sshCfg, true)
  assert.equal(sshReport.format, 'openssh')
  assert.equal(sshReport.hosts.length, 1)
  assert.equal(sshReport.hosts[0].jump, 'jump@bastion.internal:22')
  assert.equal(sshReport.hosts[0].forwardAgent, true)

  const withTunnels = profile(
    {
      host: '10.0.0.10',
      user: 'root',
      port: 22,
      native: true,
      forwardAgent: true,
      tunnels: [
        { kind: 'local', localPort: 3307, remotePort: 0, targetHost: '127.0.0.1', targetPort: 3306 },
        { kind: 'socks5', localPort: 1080, remotePort: 0, targetHost: '', targetPort: 0 },
      ],
    },
    true,
  )
  assert.equal(withTunnels?.forwardAgent, true)
  assert.equal(withTunnels?.tunnels?.length, 2)
})

test('configCheck 校验 JSON/YAML/TOML/Nginx 语法、格式化 JSON 并生成保存冲突差异', () => {
  assert.equal(configCheck.validateConfigText('{"a":1}', 'json').ok, true)
  assert.equal(configCheck.validateConfigText('{"a":}', 'json').ok, false)
  assert.equal(configCheck.formatJsonText('{"b":2,"a":1}'), '{\n  "b": 2,\n  "a": 1\n}')

  assert.equal(configCheck.validateConfigText('key: value\n  child: ok', 'yaml').ok, true)
  assert.equal(configCheck.validateConfigText('\tbad: tab', 'yaml').ok, false)

  assert.equal(configCheck.validateConfigText('[server]\nport = 8080', 'toml').ok, true)
  assert.equal(configCheck.validateConfigText('[server\nport = 8080', 'toml').ok, false)

  assert.equal(configCheck.validateConfigText('server {\n  listen 80;\n}', 'nginx').ok, true)
  assert.equal(configCheck.validateConfigText('server {\n  listen 80\n}', 'nginx').ok, false)

  const diff = configCheck.buildConflictDiff('port = 80\nworkers = 4\n', 'port = 80\nworkers = 8\n')
  assert.ok(diff.some((d) => d.kind === 'remote' && d.text === 'workers = 4'))
  assert.ok(diff.some((d) => d.kind === 'local' && d.text === 'workers = 8'))
})

test('主机自定义颜色标记规范化校验并兼容旧环境色标', () => {
  const custom = profile({ ...host, color: ' #8B5CF6 ' }, false)
  assert.equal(custom?.color, '#8b5cf6')
  assert.equal(model.hostColor(custom), '#8b5cf6')
  assert.equal(model.hostColorLabel(custom), '紫色')

  const arbitrary = profile({ ...host, color: '#1A2B3C' }, false)
  assert.equal(arbitrary?.color, '#1a2b3c')
  assert.equal(model.hostColorLabel(arbitrary), '#1A2B3C')

  // Reject invalid color strings (XSS / CSS injection / shorthand)
  for (const bad of ['red', '#fff', 'url(x)', '#123456;background:red']) {
    assert.equal(profile({ ...host, color: bad }, false)?.color, undefined, bad)
  }

  // Backward compatibility: legacy env without explicit color falls back to envMeta color
  const legacy = profile({ ...host, env: 'prod' }, false)
  assert.equal(model.hostColor(legacy), '#ef4444')
  // Explicit custom color takes precedence over legacy env
  assert.equal(model.hostColor({ env: 'prod', color: '#06b6d4' }), '#06b6d4')
})
