import test from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

function sandbox(t) {
  const cwd = mkdtempSync(join(tmpdir(), 'novashell-release-'))
  t.after(() => rmSync(cwd, {recursive:true,force:true}))
  const options = { cwd, encoding:'utf8', stdio:'pipe' }
  const run = (script, args, tag) => execFileSync(process.execPath, [resolve('tools/'+script+'.mjs'),...args], {
    ...options, env:{ ...process.env, GITHUB_REF_NAME:tag ?? '', GITHUB_REF_TYPE:tag ? 'tag' : '' }
  })
  return {cwd,run,git: (...args) => execFileSync('git',args,options).trim()}
}

test('sync versions, check tag mismatch and reject invalid versions', t => {
  const {cwd,run} = sandbox(t)
  mkdirSync(join(cwd,'src-tauri'))
  for (const file of ['package.json','package-lock.json','src-tauri/tauri.conf.json','src-tauri/Cargo.toml','src-tauri/Cargo.lock'])
    copyFileSync(file,join(cwd,file))
  run('version',['1.2.3-beta.1'])
  run('version',[],'v1.2.3-beta.1')
  assert.throws(()=>run('version',[],'v1.2.3'))
  assert.throws(()=>run('version',['1.2']))
  assert.equal(JSON.parse(readFileSync(join(cwd,'package.json'))).version,'1.2.3-beta.1')
})

test('updates branch advances from beta to stable without reverting to an older version', t => {
  const {cwd,run,git} = sandbox(t)
  git('init','-b','main')
  git('init','--bare','remote.git')
  git('remote','add','origin',join(cwd,'remote.git'))
  mkdirSync(join(cwd,'.tools/release'),{recursive:true})
  for(const version of ['1.0.0-beta','1.0.0-beta.2','1.0.0','1.0.0-beta.3','0.9.0']){
    writeFileSync(join(cwd,'.tools/release/latest.json'),JSON.stringify({version}))
    run('publish-feed',[],'v'+version)
  }
  assert.equal(JSON.parse(git('show','origin/updates:beta.json')).version,'1.0.0')
  assert.equal(git('rev-list','--count','origin/updates'),'3')
  assert.equal(git('branch','--show-current'),'main')
})
