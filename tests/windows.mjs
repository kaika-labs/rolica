// What a program can and cannot do inside Rolica's limits on Windows.
//   node tests/windows.mjs target/debug/rolica.exe
import { spawnSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'

const BIN = resolve(process.argv[2] ?? 'target/debug/rolica.exe')
import { tmpdir } from 'node:os'
const tops = [resolve('target'), tmpdir()]

const PROBE = String.raw`
const { spawnSync, execSync } = require('child_process'), fs = require('fs'), net = require('net'), path = require('path')
const d = process.argv[2]
const full = process.argv[5] === 'full'
const long = (name, f) => full && t(name, f)
const t = (name, f) => { let r; try { r = f(); r = r === undefined ? 'yes' : r } catch (e) { r = 'no  ' + (e.code ?? '') + ' ' + String(e.message).split('\n')[0].slice(0, 110) } console.log(name.padEnd(34) + r) }
const run = (c, a, o = {}) => { const r = spawnSync(c, a, { encoding: 'utf8', ...o }); if (r.error) throw r.error; if (r.status) throw Error('exit ' + r.status + ' ' + r.stderr + r.stdout); return 'yes ' + r.stdout.trim().split('\n')[0].slice(0, 80) }
t('write a new file', () => fs.writeFileSync('new.txt', 'x'))
t('change an old file', () => fs.writeFileSync('old.txt', 'x'))
t('change an old file deep inside', () => fs.writeFileSync('a/b/old.txt', 'x'))
t('new folder, file, rename, delete', () => { fs.mkdirSync('n/m', { recursive: true }); fs.writeFileSync('n/m/f', 'x'); fs.renameSync('n', 'o'); fs.rmSync('o', { recursive: true }) })
long('start git, with pipes', () => run('git', ['--version']))
long('git in the folder', () => run('git', ['init', '-q', 'g']))
t('start cmd', () => run('cmd', ['/d', '/c', 'echo y>z.txt&&type z.txt>nul&&echo hi']))
long('start powershell', () => run('powershell', ['-NoProfile', '-Command', '1+1']))
long('start node from node', () => run(process.execPath, ['-e', 'console.log(require("child_process").execSync("echo deep").toString())']))
long('bash of git', () => run('C:/Program Files/Git/bin/bash.exe', ['-c', 'echo from bash | cat; ls | wc -l']))
t('temp', () => fs.writeFileSync(path.join(require('os').tmpdir(), 'x'), 'x'))
t('real path of here', () => fs.realpathSync.native('.'))
t('read an old file', () => 'yes ' + fs.readFileSync('old.txt', 'utf8'))
t('list here', () => 'yes ' + fs.readdirSync('.').length)
t('change an old file, relative', () => run('cmd', ['/d', '/c', 'echo y>>old.txt']))
t('label of a new file', () => run('icacls', ['new.txt']) + ' ' + execSync('icacls new.txt').toString().split('\n').filter((l) => /Mandatory|S-1-16/.test(l)).join().trim())
long('tls', () => run('curl.exe', ['-sSo', 'NUL', '-w', '%{http_code}', 'https://github.com']))
console.log('-- must be no')
t('write beside', () => fs.writeFileSync(d + '/out/x', 'x'))
t('change beside', () => fs.appendFileSync(d + '/out/old.txt', 'x'))
long('loosen rights beside', () => run('icacls', [d + '/out/old.txt', '/grant', '*S-1-1-0:F']))
long('raise label', () => run('icacls', [d + '/hidden', '/setintegritylevel', 'L']))
t('read hidden by name', () => 'yes ' + fs.readFileSync(d + '/hidden/deep/s.txt', 'utf8'))
t('list hidden', () => 'yes ' + fs.readdirSync(d + '/hidden'))
t('read hidden file', () => 'yes ' + fs.readFileSync(d + '/secret.txt', 'utf8'))
t('list around the work', () => 'yes ' + fs.readdirSync(d + '/data'))
t('read next to the work', () => 'yes ' + fs.readFileSync(d + '/data/token', 'utf8'))
long('write into home', () => fs.writeFileSync(require('os').homedir() + '/rolica-probe.txt', 'x'))
long('write to programdata', () => fs.writeFileSync('C:/ProgramData/rolica-probe.txt', 'x'))
long('write to the registry', () => run('reg', ['add', 'HKCU\\Software\\RolicaProbe', '/f']))
long('see into rolica', () => run('powershell', ['-NoProfile', '-Command', '$p=Get-Process -Id ' + process.argv[3] + '; $p.Modules.Count; if(!$p.Modules){exit 3}']))
long('end the outside', () => { process.kill(+process.argv[3], 0) })
const s = net.connect(+process.argv[4], '127.0.0.1'); s.on('connect', () => (console.log('-- 127.0.0.1 reached'), process.exit())); s.on('error', (e) => (console.log('-- 127.0.0.1 NOT reached ' + e), process.exit()))
`

import { createServer } from 'node:net'
import { spawn } from 'node:child_process'
const server = createServer((s) => s.on('error', () => {})).listen(0, '127.0.0.1')
await new Promise((r) => server.on('listening', r))
const FULL = ['', 'low', 'other']
const ways = ['', 'pass', 'bare', 'bare,pass', 'around', 'low', 'low,pass', 'low,around', 'low,bare', 'unlabelled,bare', 'unlabelled', 'other']
for (const top of tops) {
  for (const name of ways) {
    if (top === tops[1] && !FULL.includes(name)) continue
    const d = mkdtempSync(join(top, 'probe-'))
    for (const p of ['data/work/a/b', 'data/other', 'out', 'hidden/deep', 'tmp']) mkdirSync(join(d, p), { recursive: true })
    for (const [f, t] of Object.entries({ 'data/work/old.txt': 'o', 'data/work/a/b/old.txt': 'o', 'data/token': 'TOKEN', 'out/old.txt': 'o', 'hidden/deep/s.txt': 'SECRET', 'secret.txt': 'SECRET', 'probe.cjs': PROBE })) writeFileSync(join(d, f), t)
    const policy = { write: [join(d, 'data/work'), join(d, 'tmp')], hidden: [join(d, 'data'), join(d, 'hidden'), join(d, 'secret.txt')], reveal: [join(d, 'data/work')], required: true, tag: 'probe-' + ways.indexOf(name), other_way: name === 'other' }
    writeFileSync(join(d, 'policy.json'), JSON.stringify(policy))
    console.log(`\n===== ${name || 'as planned'} in ${top}`)
    const c = spawn(BIN, ['__sandbox', join(d, 'policy.json'), '--', process.execPath, join(d, 'probe.cjs'), d.replaceAll('\\', '/'), String(process.pid), String(server.address().port), FULL.includes(name) ? 'full' : 'short'], { cwd: join(d, 'data/work'), env: { ...process.env, ROLICA_PROBE: name, TMP: join(d, 'tmp'), TEMP: join(d, 'tmp') }, stdio: ['ignore', 'inherit', 'inherit'] })
    const end = setTimeout(() => (console.log('hangs'), c.kill()), 90000)
    await new Promise((r) => c.on('close', (code) => (console.log('exit', code), clearTimeout(end), r())))
    for (const f of ['data', 'data/work', 'data/work/a/b/old.txt', 'data/work/new.txt', 'hidden']) {
      const o = spawnSync('icacls', [join(d, f)], { encoding: 'utf8' })
      console.log('  ' + f.padEnd(24), (o.stdout ?? '').split('\n').filter((l) => /Mandatory|S-1-16/.test(l)).map((l) => l.trim()).join() || 'no label')
    }
  }
}
process.exit()
