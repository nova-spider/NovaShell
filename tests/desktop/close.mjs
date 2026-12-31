import assert from 'node:assert/strict'
import { setTimeout as pause } from 'node:timers/promises'

// Verify real process termination before the harness can do forced cleanup.
export async function exitFromTitleBar(page, main, confirm = false, fromTray = false) {
  const close = page.locator('.win-controls .win-close')
  const click = async button => {
    try { await button.click() }
    catch (e) { if (!page.isClosed()) throw e }
  }
  const pref = await page.evaluate(() => JSON.parse(localStorage.preferences).closeAction)
  if (fromTray) {
    await page.evaluate(() => {
      const event = 'tray-exit'
      const ids = Object.getOwnPropertyNames(window.__internal_unstable_listeners_object_id__[event])
      window.__internal_unstable_listeners_function_id__({event,payload:null},ids)
    })
  } else await click(close)
  if (!fromTray && pref === 'ask') await click(page.locator('.close-choice .danger'))
  else if (confirm) await click(page.locator('dialog.confirm-dialog button.danger-solid'))
  for (let i = 0; i < 100 && main.exitCode === null; i++) await pause(50)
  assert.equal(main.exitCode, 0, 'close button must terminate the desktop process normally')
  console.log(fromTray ? 'verified tray exit event' : 'verified title bar close, exit code', main.exitCode)
}
