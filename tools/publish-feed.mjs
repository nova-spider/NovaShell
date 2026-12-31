import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { strict as assert } from 'node:assert'

// Keep a separate, single-file history. Never switch the source checkout or force-push.
const git = (args, input) => execFileSync('git', args, {input, encoding:'utf8'}).trim()
const data = readFileSync('.tools/release/latest.json')
const {version} = JSON.parse(data)
assert.equal('v'+version, process.env.GITHUB_REF_NAME)
const parents = []
if (git(['ls-remote','--heads','origin','updates'])) {
  git(['fetch','origin','refs/heads/updates'])
  const previous = git(['rev-parse','FETCH_HEAD'])
  assert.equal(git(['ls-tree','--name-only',previous]), 'beta.json')
  const old = JSON.parse(git(['show',previous+':beta.json'])).version
  const parts = s => s.split('-')[0].split('.').map(Number).concat(s.includes('-beta') ? Number(s.split('-beta.')[1] ?? 0) : Infinity)
  const a = parts(version), b = parts(old)
  const i = a.findIndex((x,i)=>x!==b[i])
  if (i < 0 || a[i] < b[i]) {
    console.log('Keeping existing beta feed', old)
    process.exit(0)
  }
  parents.push('-p', previous)
}
const blob = git(['hash-object','-w','--stdin'], data)
const tree = git(['mktree'], '100644 blob '+blob+'\tbeta.json\n')
const commit = git(['-c','user.name=github-actions[bot]','-c','user.email=41898282+github-actions[bot]@users.noreply.github.com','commit-tree',tree,...parents,'-m','Publish update '+version])
git(['push','origin',commit+':refs/heads/updates'])
