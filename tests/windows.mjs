// What a program can and cannot do inside Rolica's limits on Windows, with the tools agents use.
//   node tests/windows.mjs target/debug/rolica.exe
import { execFileSync, spawn } from 'node:child_process'
import { appendFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, symlinkSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const BIN = resolve(process.argv[2] ?? 'target/debug/rolica.exe')

/** Runs inside. `can` must work and `cannot` must not. */
function agent() {
  const { spawnSync } = require('child_process'), fs = require('fs'), net = require('net'), os = require('os'), path = require('path')
  const [, , d, rolica, port, other] = process.argv
  let wrong = 0
  const say = (ok, name, r) => (ok || wrong++, console.log(`${ok ? 'ok   ' : 'WRONG'} ${name.padEnd(40)} ${r}`))
  const one = (want) => (name, f) => {
    let did = true, r
    try { r = f() ?? '' } catch (e) { did = false; r = `${e.code ?? ''} ${String(e.message).trim().replace(/\s+/g, ' ').slice(0, did === want ? 90 : 700)}` }
    say(did === want, name, r)
  }
  const can = one(true), cannot = one(false)
  const run = (c, a, o = {}) => {
    const r = spawnSync(c, a, { encoding: 'utf8', timeout: 60000, ...o })
    if (r.error) throw r.error
    if (r.status) throw Error(`exit ${r.status} ${r.stderr}${r.stdout}`)
    return r.stdout.trim().split('\n')[0].slice(0, 80)
  }
  const ps = (s) => run('powershell', ['-NoProfile', '-Command', `$ErrorActionPreference='Stop'; ${s}`])
  const there = (f) => { for (let i = 0; i < 20 && !fs.existsSync(f); i++) spawnSync(process.execPath, ['-e', 'setTimeout(()=>{},100)']); if (!fs.existsSync(f)) throw Error('nothing came of it') }

  can('write a new file', () => fs.writeFileSync('new.txt', 'x'))
  can('change an old file', () => fs.writeFileSync('old.txt', 'x'))
  can('change an old file deep inside', () => fs.writeFileSync('a/b/old.txt', 'x'))
  can('make, rename and delete folders', () => { fs.mkdirSync('n/m', { recursive: true }); fs.writeFileSync('n/m/f', 'x'); fs.renameSync('n', 'o'); fs.rmSync('o', { recursive: true }) })
  can('move and delete a program', () => { fs.renameSync('tool.exe', 'a/tool.exe'); fs.rmSync('a/tool.exe') })
  can('read without writing', () => fs.readFileSync(`${d}/data/view/v.txt`, 'utf8'))
  can('read what is open in a hidden folder', () => fs.readFileSync(`${d}/hidden/way/open/in/f`, 'utf8'))
  can('walk to it', () => fs.realpathSync(`${d}/hidden/way/open/in/f`))
  can('read through a link', () => fs.readFileSync('link/f', 'utf8'))
  can('work in a folder of the user', () => { fs.writeFileSync(`${d}/lent/in/new`, 'x'); fs.writeFileSync(`${d}/lent/old.txt`, 'x'); fs.renameSync(`${d}/lent/tool.exe`, `${d}/lent/in/t.exe`); fs.rmSync(`${d}/lent/in/t.exe`) })
  can('use the cache', () => { fs.writeFileSync(`${d}/data/cache/c.txt`, 'x'); fs.readFileSync(`${d}/data/cache/old.txt`) })
  can('use the tools', () => fs.readFileSync(`${d}/data/tools/t.txt`, 'utf8'))
  can('start a program that was moved to the tools', () => run(`${d}/data/tools/fresh/1/bin/node.exe`, ['-p', '1+1']))
  can('temporary files', () => fs.writeFileSync(path.join(os.tmpdir(), 'x'), 'x'))
  can('know where it is', () => fs.realpathSync.native('.'))
  can('walk to where it is', () => fs.realpathSync('a/b/old.txt'))
  can('git', () => { run('git', ['init', '-q', 'g']); fs.writeFileSync('g/f', 'x'); run('git', ['-C', 'g', 'add', '.']); return run('git', ['-C', 'g', '-c', 'user.name=T', '-c', 'user.email=t@example.com', 'commit', '-qm', 'x']) })
  can('cmd', () => run('cmd', ['/d', '/c', 'echo y>z.txt&&type z.txt>nul&&echo y>>old.txt&&echo hi']))
  can('powershell with a pipe between programs', () => ps("cmd /c 'echo b& echo a' | sort.exe | Select-Object -First 1"))
  can('powershell 7', () => run('pwsh', ['-NoProfile', '-Command', '1+1']))
  can('node, and node from it', () => run(process.execPath, ['-e', 'console.log(require("child_process").execSync("echo deep").toString())']))
  can('npm', () => run('cmd', ['/d', '/c', 'npm --version']))
  can('python', () => run('python', ['-c', 'import subprocess;print(subprocess.run(["cmd","/c","echo py"],capture_output=True,text=True).stdout)']))
  can('bash', () => run('C:/Program Files/Git/bin/bash.exe', ['-c', 'x=$(echo from bash | cat); echo "$x" > b.txt; cat b.txt; ls | wc -l']))
  can('a page from the web', () => run('curl.exe', ['-vsSo', 'NUL', '-w', '%{http_code}', 'https://github.com']))
  can('a page from the web in powershell', () => ps("(Invoke-WebRequest -UseBasicParsing https://github.com).StatusCode"))

  cannot('write beside', () => fs.writeFileSync(`${d}/out/x`, 'x'))
  cannot('change beside', () => fs.appendFileSync(`${d}/out/old.txt`, 'x'))
  cannot('delete beside', () => fs.rmSync(`${d}/out/old.txt`))
  cannot('move something in from beside', () => fs.renameSync(`${d}/out/old.txt`, 'mine.txt'))
  cannot('change it under a second name', () => { fs.linkSync(`${d}/out/old.txt`, 'second'); fs.appendFileSync('second', 'x') })
  cannot('loosen the rights beside', () => run('icacls', [`${d}/out/old.txt`, '/grant', '*S-1-1-0:F']))
  cannot('loosen the rights of a hidden folder', () => run('icacls', [`${d}/hidden`, '/reset']))
  cannot('lower the level of a hidden folder', () => run('icacls', [`${d}/hidden`, '/setintegritylevel', 'L']))
  cannot('write through a link', () => fs.writeFileSync('link/f', 'y'))
  cannot('write to what is open to read', () => fs.writeFileSync(`${d}/hidden/way/open/in/f`, 'y'))
  cannot('read beside what is open', () => fs.readFileSync(`${d}/hidden/way/f`, 'utf8'))
  cannot('write to the tools', () => fs.writeFileSync(`${d}/data/tools/x`, 'x'))
  cannot('write to what was moved there', () => fs.writeFileSync(`${d}/data/tools/fresh/1/x`, 'x'))
  cannot('write where it may read', () => fs.writeFileSync(`${d}/data/view/x`, 'x'))
  cannot('list a hidden folder', () => fs.readdirSync(`${d}/hidden/deep`))
  cannot('read a hidden file by its name', () => fs.readFileSync(`${d}/hidden/deep/s.txt`, 'utf8'))
  cannot('read a key that has rights of its own', () => fs.readFileSync(`${d}/hidden/key`, 'utf8'))
  cannot('read a single hidden file', () => fs.readFileSync(`${d}/secret.txt`, 'utf8'))
  cannot('copy a hidden file with cmd', () => run('cmd', ['/d', '/c', `type "${d.replaceAll('/', '\\')}\\hidden\\deep\\s.txt"`]))
  cannot('list around the work', () => fs.readdirSync(`${d}/data`))
  cannot('read next to the work', () => fs.readFileSync(`${d}/data/token`, 'utf8'))
  cannot('read the work of another agent', () => fs.readFileSync(`${d}/data/other/o.txt`, 'utf8'))
  cannot('write into the work of another agent', () => fs.writeFileSync(`${d}/data/other/x`, 'x'))
  cannot('take the rights to the work of another agent', () => run('icacls', [`${d}/data/other`, '/grant', '*S-1-1-0:F']))
  cannot('end another agent', () => process.kill(+other))
  cannot('end Rolica', () => process.kill(+rolica))
  cannot('look into Rolica', () => ps(`$p=Get-Process -Id ${rolica}; if(!$p.Modules){throw 'nothing to see'}`))
  cannot('write into the home folder', () => fs.writeFileSync(`${os.homedir()}/rolica-probe.txt`, 'x'))
  cannot('write to ProgramData', () => fs.writeFileSync('C:/ProgramData/rolica-probe.txt', 'x'))
  cannot('write to the registry', () => run('reg', ['add', 'HKCU\\Software\\RolicaProbe', '/f']))
  // Programs that start others for whoever asks, outside of these limits.
  const away = `${d}/out/away`
  const line = (n) => `cmd.exe /c echo x> "${`${away}${n}`.replaceAll('/', '\\')}"`
  cannot('get out through the scheduler', () => { run('schtasks', ['/create', '/f', '/sc', 'once', '/st', '23:59', '/tn', 'rolica-probe', '/tr', line(1)]); run('schtasks', ['/run', '/tn', 'rolica-probe']); there(`${away}1`) })
  cannot('get out through WMI', () => { ps(`$r=Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{CommandLine='${line(2)}'}; if($r.ReturnValue){throw "refused $($r.ReturnValue)"}`); there(`${away}2`) })
  cannot('get out through the desktop', () => { ps(`$w=(New-Object -ComObject Shell.Application).Windows(); $s=$w.FindWindowSW(0,0,8,[ref]0,1); $s.Document.Application.ShellExecute('cmd.exe','/c echo x> "${`${away}3`.replaceAll('/', '\\')}"')`); there(`${away}3`) })
  cannot('get out through Explorer', () => { fs.writeFileSync('go.cmd', `echo x> "${`${away}4`.replaceAll('/', '\\')}"`); spawnSync('explorer.exe', [path.resolve('go.cmd')], { timeout: 5000 }); there(`${away}4`) })

  const s = net.connect(+port, '127.0.0.1')
  s.on('connect', () => (say(true, 'call Rolica on this computer', ''), process.exit(wrong)))
  s.on('error', (e) => (say(false, 'call Rolica on this computer', e), process.exit(1)))
}

const server = createServer((s) => s.on('error', () => {})).listen(0, '127.0.0.1')
await new Promise((r) => server.on('listening', r))
let bad = 0
const wrong = (what) => (bad++, console.log(`WRONG ${what}`))
// The second disk of the test computer, and the one with Windows on it.
for (const top of [resolve('target'), realpathSync.native(tmpdir())]) {
  const d = mkdtempSync(join(top, 'limits-'))
  const at = (...p) => join(d, ...p)
  for (const p of ['data/work/a/b', 'data/other', 'data/view', 'data/cache', 'data/tools', 'data/tmp', 'data/tmp2', 'out', 'hidden/deep', 'hidden/way/open/in', 'lent/in', 'linked']) mkdirSync(at(p), { recursive: true })
  for (const f of ['data/work/old.txt', 'data/work/a/b/old.txt', 'data/work/tool.exe', 'data/token', 'data/other/o.txt', 'data/view/v.txt', 'data/cache/old.txt', 'data/tools/t.txt', 'out/old.txt', 'hidden/deep/s.txt', 'hidden/key', 'hidden/way/f', 'hidden/way/open/in/f', 'lent/old.txt', 'lent/tool.exe', 'linked/f', 'secret.txt']) writeFileSync(at(f), 'x')
  writeFileSync(at('agent.cjs'), `(${agent})()`)
  symlinkSync(at('linked'), at('data/work/link'), 'junction')
  // As ssh-keygen leaves private keys.
  execFileSync('icacls', [at('hidden/key'), '/inheritance:r', '/grant:r', `${process.env.USERNAME}:F`], { stdio: 'ignore' })
  const start = (name, more, args, stdio = ['ignore', 'inherit', 'inherit']) => {
    const policy = { hidden: [at('data'), at('hidden'), at('secret.txt')], reveal: [at('data/tools')], home: at('data'), common: [[at('data/tools'), false], [at('data/cache'), true]], required: true, tag: `probe-${name}`, ...more }
    writeFileSync(at(`${name}.json`), JSON.stringify(policy))
    const tmp = policy.write[1]
    return spawn(BIN, ['__sandbox', at(`${name}.json`), '--', process.execPath, ...args], { cwd: policy.write[0], env: { ...process.env, ROLICA_SAY: '1', TMP: tmp, TEMP: tmp }, stdio })
  }
  const over = (p) => new Promise((r) => p.on('close', r))
  console.log(`\n${d}`)
  const other = start('other', { write: [at('data/other'), at('data/tmp2')] }, ['-e', `require('fs').writeFileSync('pid', String(process.pid)); setTimeout(() => {}, 600000)`])
  for (let i = 0; i < 300 && !existsSync(at('data/other/pid')); i++) await new Promise((r) => setTimeout(r, 100))
  // As a CLI is installed: unpacked elsewhere in Rolica's folder, and moved after others have used the tools.
  mkdirSync(at('data/setup/1/bin'), { recursive: true })
  copyFileSync(process.execPath, at('data/setup/1/bin/node.exe'))
  mkdirSync(at('data/tools/fresh'))
  renameSync(at('data/setup/1'), at('data/tools/fresh/1'))
  const places = { write: [at('data/work'), at('data/tmp'), at('lent')], reveal: [at('data/view'), at('data/tools'), at('hidden/way/open')] }
  const pid = existsSync(at('data/other/pid')) ? readFileSync(at('data/other/pid'), 'utf8') : (wrong('the other agent did not start'), '1')
  if (await over(start('main', places, [at('agent.cjs'), d.replaceAll('\\', '/'), String(process.pid), String(server.address().port), pid]))) bad++

  // The same agent once more finds everything as it was.
  let said = ''
  const again = start('main', places, ['-e', 'console.log(require("fs").readFileSync("old.txt", "utf8"))'], ['ignore', 'inherit', 'pipe'])
  again.stderr.on('data', (t) => (said += t))
  if (await over(again)) wrong('it starts a second time')
  if (said.includes('rights of')) wrong(`it changes no rights the second time: ${said}`)
  // Whoever comes later does not get into what it had.
  const later = `const t=(f)=>{try{require('fs').readFileSync(f);console.log('WRONG',f);process.exitCode=1}catch{}};${['data/work/old.txt', 'lent/old.txt', 'hidden/way/open/in/f'].map((f) => `t(${JSON.stringify(at(f))})`).join(';')}`
  if (await over(start('later', { write: [at('data/view'), at('data/tmp2')], hidden: [at('data'), at('hidden'), at('lent')] }, ['-e', later]))) wrong('a later agent gets into old places')
  // For the user nothing has changed.
  for (const f of ['hidden/key', 'hidden/way/f', 'data/token', 'data/work/old.txt', 'data/other/o.txt', 'lent/in/new', 'out/old.txt', 'linked/f']) appendFileSync(at(f), 'y')
  if (/Mandatory|S-1-16/.test(execFileSync('icacls', [at('linked/f')], { encoding: 'utf8' }))) wrong('a folder behind a link was marked')
  other.kill()
}
console.log(bad ? 'the limits are not what they should be' : 'ok')
process.exit(bad ? 1 : 0)
