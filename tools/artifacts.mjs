import { readFileSync, writeFileSync, mkdirSync, copyFileSync, readdirSync, statSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { strict as assert } from 'node:assert'
import './version.mjs'

const {version} = JSON.parse(readFileSync('package.json'))
const release = 'src-tauri/target/release/'
const setup = 'NovaShell_' + version + '_x64-setup.exe'
const dir = '.tools/release/'
mkdirSync(dir, {recursive:true})
const portable = 'NovaShell-' + version + '.exe'
const files = [setup, setup + '.sig', portable, 'latest.json', 'LICENSE']
assert.ok(readdirSync(dir).every(file => [...files,'SHA256SUMS.txt'].includes(file)), 'Unexpected release files, use a clean staging directory')
for (const name of [setup, setup + '.sig']) copyFileSync(release + 'bundle/nsis/' + name, dir + name)
copyFileSync(release + 'novashell.exe', dir + portable)
copyFileSync('LICENSE', dir + 'LICENSE')
const signature = readFileSync(dir + setup + '.sig','utf8').trim()
const comment = Buffer.from(signature,'base64').toString().split(/\r?\n/)[2]
assert.ok(comment?.split('\t').includes('version:' + version), 'Expected a signature bound to this version')
const notes = readFileSync('CHANGELOG.md','utf8').split(/^## /m).find(s=>s.startsWith(version + '\n') || s.startsWith(version + '\r\n'))?.split('\n').slice(1).join('\n').trim()
assert.ok(notes, 'Missing changelog for ' + version)
const url = 'https://github.com/nova-spider/NovaShell/releases/download/v' + version + '/' + setup
const manifest = {version, notes, pub_date:new Date().toISOString(), size:statSync(dir + setup).size,
  platforms:{'windows-x86_64':{url, signature}}}
writeFileSync(dir+'latest.json', JSON.stringify(manifest,null,2)+'\n')
const sums = files.map(name=>createHash('sha256').update(readFileSync(dir + name)).digest('hex')+'  '+name)
writeFileSync(dir+'SHA256SUMS.txt', sums.join('\n')+'\n')
writeFileSync('.tools/release-notes.md',notes+'\n\nWindows x64 · [安装包]('+url+') · [绿色版]('+url.replace(setup,portable)+')\n\n更新包使用 Tauri 签名。未使用 Windows Authenticode 签名。请核对 SHA256SUMS.txt。\n')
