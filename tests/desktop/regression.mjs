import { spawnSync } from 'node:child_process'

const cases = [
  ['workspace', 'run'],
  ['services', 'run', { NOVASHELL_SERVICES_ONLY: '1' }],
  ['history', 'run', { NOVASHELL_HISTORY_ONLY: '1' }],
  ['tray', 'run', { NOVASHELL_CLOSE_ONLY: 'ssh' }],
  ['exit', 'run', { NOVASHELL_CLOSE_ONLY: 'empty' }],
  ['drop', 'run', { NOVASHELL_DROP_ONLY: '1' }],
  ['resume', 'resume'],
  ['resume after exit', 'resume', { NOVASHELL_EXIT_DURING_TRANSFER: '1' }],
  ['layout and latency', 'run', { NOVASHELL_AUDIT_ONLY: '1' }],
]
const env = { ...process.env }
for (const [, , flags] of cases) {
  for (const key of Object.keys(flags ?? {})) delete env[key]
}
// Desktop tests share the single-instance lock. Start the next case only after exit.
for (const [name, runner, flags] of cases) {
  const result = spawnSync(process.execPath, ['tests/desktop/' + runner + '.mjs'], {
    env: { ...env, ...flags },
    stdio: 'inherit',
  })
  console.log(result.status === 0 ? 'PASS' : 'FAIL', name)
  if (result.error) throw result.error
  if (result.status !== 0) process.exitCode = 1
}
