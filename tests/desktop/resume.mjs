import { exitFromTitleBar } from './close.mjs'
﻿import { spawn } from 'node:child_process'
import { chromium } from 'playwright-core'
import path from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { readFileSync, mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { once } from 'node:events'
import { existsSync, writeFileSync, statSync } from 'node:fs'
import assert from 'node:assert/strict'
mkdirSync('.tools/ui-test', { recursive: true })
const folder = mkdtempSync(path.join(tmpdir(), 'ns-smoke-'))

const server = spawn('python', ['tests/desktop/loopback.py'], {
  windowsHide: true,
  stdio: ['pipe', 'pipe', 'inherit'],
})
try {
  const { pin, port, token, path: keyPath } = JSON.parse(String((await once(server.stdout, 'data'))[0]))
  for (const batch of [false, true])
    for (const upload of [false, true]) {
      const key = crypto.randomUUID()
      const home = path.join(path.dirname(keyPath), 'home')
      const dir = path.join(folder, 'config', 'transfers')
      const record = path.join(dir, key + '.json')
      mkdirSync(dir, { recursive: true })
      const data = Buffer.alloc(16 * 1024 * 1024)
      for (let i = 0; i < data.length; i++) data[i] = i % 251
      const sub = '测试-' + key.slice(0, 6)
      const members = batch ? [sub + '-first', sub + '/payload.bin', sub + '-last'] : [sub + '.bin']
      const root = upload ? folder : home
      const target = upload ? home : folder
      const slot = batch ? 1 : 0
      const destination = path.join(target, members[slot])
      const part = path.join(path.dirname(destination), '.novashell-' + key + (batch ? '-1' : '') + '.part')
      const times = []
      const files = members.map((name, i) => {
        const source = path.join(root, name)
        mkdirSync(path.dirname(source), { recursive: true })
        writeFileSync(source, i === slot ? data : Buffer.from('small'))
        times.push(statSync(source, { bigint: true }).mtimeNs)
        return {
          local: path.join(folder, name),
          remote: '/' + name,
          source: {
            size: statSync(source).size,
            modified: upload ? 'NS' + i : Math.floor(statSync(source).mtimeMs / 1000),
          },
          target: null,
        }
      })
      if (!batch) writeFileSync(part, data.subarray(0, 131075))
      const selection = [members[0], sub, members[2]]
      const task = batch
        ? {
            local: folder,
            remote: '/',
            source: { size: data.length + 10, modified: null },
            target: null,
            batch: {
              name: '混合任务',
              dirs: [],
              files: [],
              scan: upload
                ? { Upload: { paths: selection.map((n) => path.join(folder, n)), overwrite: false } }
                : { Download: { names: selection } },
            },
          }
        : files[0]
      writeFileSync(
        record,
        JSON.stringify({ key, peer: ['127.0.0.1', port, 'fixture', pin, ''], upload, ...task }).replace(
          /"NS(\d+)"/g,
          (_, i) => String(times[i]),
        ),
      )
      let finishedTime
      for (const phase of [0, 1]) {
        const profile = path.join(folder, 'view' + batch + upload + phase)
        mkdirSync(profile)
        const main = spawn(path.resolve(process.env.NOVASHELL_TEST_EXE || 'src-tauri/target/release/novashell.exe'), [], {
          windowsHide: true,
          stdio: 'ignore',
          env: {
            ...process.env,
            WEBVIEW2_USER_DATA_FOLDER: profile,
            NOVASHELL_CONFIG_DIR: path.join(folder, 'config'),
            WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=0',
          },
        })
        let browser, page
        try {
          let debugPort
          for (let i = 0; i < 100; i++) {
            try {
              debugPort = Number(
                readFileSync(path.join(profile, 'EBWebView', 'DevToolsActivePort'), 'utf8').split(/\r?\n/)[0],
              )
              if (debugPort) break
            } catch {}
            await pause(100)
          }
          if (!debugPort) throw Error('missing port ' + folder)
          await pause(600)
          browser = await chromium.connectOverCDP('http://127.0.0.1:' + debugPort)
          page = browser.contexts()[0].pages()[0]
          page.setDefaultTimeout(4500)

          await page.locator('.quick input').fill('fixture@127.0.0.1:' + port)
          await page.locator('.quick .primary').click()
          await page.locator('dialog input[type=checkbox]').first().check()
          await page.locator('dialog input[type=password]').fill(token)
          await page.locator('dialog button.primary').click()
          await page.locator('.queue-toggle').click()
          if (batch)
            await page
              .locator('.pending-job')
              .filter({ hasText: phase ? '已完成 1/3' : '待重新扫描' })
              .waitFor()
          await page.locator('.pending-job').getByText('继续', { exact: true }).click()
          await page.locator('dialog.confirm-dialog').getByText('确认继续', { exact: true }).click()
          if (!phase) {
            for (let i = 0; i < 500 && (!existsSync(part) || statSync(part).size <= 262144); i++)
              await pause(10)
            assert.ok(statSync(part).size > 262144)
            if (batch) finishedTime = statSync(path.join(target, members[0])).mtimeMs
            if (process.env.NOVASHELL_EXIT_DURING_TRANSFER === '1') await exitFromTitleBar(page, main, true)
          } else {
            await page.locator('.queue-item.done').waitFor({ timeout: 30000 })
            assert.ok(readFileSync(destination).equals(data))
            if (batch) {
              assert.equal(statSync(path.join(target, members[0])).mtimeMs, finishedTime)
              assert.equal(readFileSync(path.join(target, members[2]), 'utf8'), 'small')
              assert.ok(
                !existsSync(path.join(dir, key + '.index')) && !existsSync(path.join(dir, key + '.plan')),
              )
            }
            assert.ok(!existsSync(record) && !existsSync(part))
            console.log(
              'Verified interrupted ' +
                (batch ? 'batch ' : 'single ') +
                (upload ? 'upload' : 'download') +
                ' after process restart, byte comparison passed',
            )
          }
        } catch (e) {
          await page?.screenshot({ path: '.tools/ui-test/resume-fail.png' })
          throw e
        } finally {
          if (main.exitCode === null) main.kill()
          await pause(500)
          await browser?.close().catch(() => {})
        }
        if (!phase) assert.ok(existsSync(part) && existsSync(record) && !existsSync(destination))
      }
    }
} finally {
  server.stdin.end('\n')
  if (path.dirname(folder) === tmpdir() && path.basename(folder).startsWith('ns-smoke-')) {
    try {
      rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 })
    } catch (e) {
      console.log('tmp cleanup failed', e.message)
    }
  }
}
