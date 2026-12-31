import { exitFromTitleBar } from './close.mjs'
import { spawn } from 'node:child_process'
import { chromium } from 'playwright-core'
import path from 'node:path'
import { setTimeout as pause } from 'node:timers/promises'
import { readFileSync, mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { run } from './smoke.mjs'
mkdirSync('.tools/ui-test', { recursive: true })
const folder = mkdtempSync(path.join(tmpdir(), 'ns-smoke-'))
async function runInstance(restarted = false) {
  const main = spawn(path.resolve(process.env.NOVASHELL_TEST_EXE || 'src-tauri/target/release/novashell.exe'), [], {
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: folder,
      NOVASHELL_CONFIG_DIR: path.join(folder, 'config'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=0',
    },
  })
  let browser, page
  try {
    let port
    for (let i = 0; i < 100; i++) {
      try {
        port = Number(
          readFileSync(path.join(folder, 'EBWebView', 'DevToolsActivePort'), 'utf8').split(/\r?\n/)[0],
        )
        if (port && restarted) {
          try {
            browser = await chromium.connectOverCDP('http://127.0.0.1:' + port)
          } catch { port = 0 }
        }
        if (port) break
      } catch {}
      await pause(100)
    }
    if (!port) throw Error('missing port ' + folder)
    await pause(600)
    browser ??= await chromium.connectOverCDP('http://127.0.0.1:' + port)
    page = browser.contexts()[0].pages()[0]
    page.setDefaultTimeout(4500)
    const logErrors = []
    page.on('pageerror', (e) => {
      logErrors.push(e.message)
      console.log('Page error', e.stack)
    })
    page.on('console', (e) => {
      if (e.type() === 'error') {
        logErrors.push(e.text())
        console.log('err', e.text())
      }
    })
    await page.waitForSelector('main')
    await pause(250)
    console.log('opened', page.url(), await page.title())
    const snap = async (n) => {
      await pause(190)
      await page.screenshot({ scale: 'css', path: '.tools/ui-test/' + n + '.png' })
    }
    await snap('home')
    if (restarted) {
      const pref = await page.evaluate(() => JSON.parse(localStorage.preferences).closeAction)
      if (pref !== 'tray') throw Error('tray preference did not survive restart')
      await page.locator('.win-close').click()
      const { once } = await import('node:events')
      const probe = spawn('python', ['tests/desktop/tray.py',String(main.pid)], {windowsHide:true, stdio:'inherit'})
      if ((await once(probe,'exit'))[0] !== 0) throw Error('tray restore failed after restart')
      await page.locator('aside .bottom button:has-text("偏好设置")').click()
      await page.locator('.settings-tabs button:has-text("终端面板")').click()
      await page.locator('select[aria-label=关闭主窗口时]').selectOption('exit')
      await page.keyboard.press('Escape')
      await exitFromTitleBar(page,main)
      console.log('verified remembered tray preference after restart and resetting it to exit')
    } else if (process.env.NOVASHELL_CLOSE_ONLY === 'empty') await exitFromTitleBar(page, main)
    else await run(page, snap, pause, () => exitFromTitleBar(page, main, true, true), main.pid)
    console.log('errors', logErrors)
    if (logErrors.length) process.exitCode = 1
  } catch (e) {
    console.error(e)
    if (page) await page.screenshot({ scale: 'css', path: '.tools/ui-test/fail.png' }).catch(() => {})
    process.exitCode = 1
  } finally {
    await browser?.close().catch(() => {})
    if (main.exitCode === null) main.kill()
    await pause(500)
  }
}
try {
  await runInstance()
  if (!process.exitCode && process.env.NOVASHELL_CLOSE_ONLY === 'ssh') await runInstance(true)
} finally {
  if (path.dirname(folder) === tmpdir() && path.basename(folder).startsWith('ns-smoke-')) {
    try {
      rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 })
    } catch (e) {
      console.log('tmp cleanup failed', e.message)
    }
  }
}
