import { readFileSync, writeFileSync } from 'node:fs'
import { strict as assert } from 'node:assert'

const read = file => readFileSync(file, 'utf8')
const current = JSON.parse(read('package.json')).version
const next = process.argv[2] ?? current
assert.match(next, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta(?:\.[1-9]\d*)?)?$/)
const entries = [
  ['package.json', /("version": ")([^"]+)/],
  ['package-lock.json', /("version": ")([^"]+)/],
  ['package-lock.json', /("":\s*\{\s*"name": "novashell",\s*"version": ")([^"]+)/],
  ['src-tauri/tauri.conf.json', /("version": ")([^"]+)/],
  ...['Cargo.toml','Cargo.lock'].map(name => ['src-tauri/' + name, /(name = "novashell"\s+version = ")([^"]+)/]),
]
const files = new Map()
for (const [file, pattern] of entries) {
  const source = files.get(file) ?? read(file)
  assert.equal(source.match(pattern)?.[2], current, file + ' version differs from package.json')
  files.set(file, source.replace(pattern, (_, prefix) => prefix + next))
}
if (process.env.GITHUB_REF_TYPE === 'tag') assert.equal(process.env.GITHUB_REF_NAME, 'v' + next)
if (next !== current) for (const [file, source] of files) writeFileSync(file, source)
console.log('NovaShell ' + next)
