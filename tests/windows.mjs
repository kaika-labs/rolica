// What a program can and cannot do inside Rolica's limits on Windows, with the tools agents use.
//   node tests/windows.mjs target/debug/rolica.exe
import { execFileSync, spawn } from 'node:child_process'
import { appendFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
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

  if (process.env.ROLICA_PROBE) {
    for (const a of [['/groups', '/fo', 'csv', '/nh'], ['/logonid'], ['/priv', '/fo', 'csv', '/nh']]) console.log(spawnSync('whoami', a, { encoding: 'utf8' }).stdout)
    can('git', () => { run('git', ['init', '-q', 'g']); fs.writeFileSync('g/f', 'x'); run('git', ['-C', 'g', 'add', '.']); return run('git', ['-C', 'g', '-c', 'user.name=T', '-c', 'user.email=t@example.com', 'commit', '-qm', 'x']) })
    can('powershell with a pipe between programs', () => ps("cmd /c 'echo b& echo a' | sort.exe | Select-Object -First 1"))
    can('node, and node from it', () => run(process.execPath, ['-e', 'console.log(require("child_process").execSync("echo deep").toString())']))
    can('bash', () => run('C:/Program Files/Git/bin/bash.exe', ['-c', 'x=$(echo from bash | cat); echo "$x" > b.txt; cat b.txt; ls | wc -l']))
    for (const n of ['needs-group', 'needs-no-group', 'level-allowed', 'level-member', 'level-refused', 'level-any']) one(n === 'needs-no-group')(n, () => fs.readFileSync(`${d}/${n}/f`, 'utf8'))
    can('a page from the web', () => run('curl.exe', ['-vsSo', 'NUL', '-w', '%{http_code}', 'https://github.com']))
    can('a page from the web in powershell', () => ps("(Invoke-WebRequest -UseBasicParsing https://github.com).StatusCode"))
    cannot('write into the work of another agent', () => fs.writeFileSync(`${d}/data/other/x`, 'x'))
    cannot('end another agent', () => process.kill(+other))
    process.exit(wrong)
  }
  can('write a new file', () => fs.writeFileSync('new.txt', 'x'))
  can('change an old file', () => fs.writeFileSync('old.txt', 'x'))
  can('change an old file deep inside', () => fs.writeFileSync('a/b/old.txt', 'x'))
  can('make, rename and delete folders', () => { fs.mkdirSync('n/m', { recursive: true }); fs.writeFileSync('n/m/f', 'x'); fs.renameSync('n', 'o'); fs.rmSync('o', { recursive: true }) })
  can('move and delete a program', () => { fs.renameSync('tool.exe', 'a/tool.exe'); fs.rmSync('a/tool.exe') })
  can('read without writing', () => fs.readFileSync(`${d}/data/view/v.txt`, 'utf8'))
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
  cannot('write where it may read', () => fs.writeFileSync(`${d}/data/view/x`, 'x'))
  cannot('list a hidden folder', () => fs.readdirSync(`${d}/hidden`))
  cannot('read a hidden file by its name', () => fs.readFileSync(`${d}/hidden/deep/s.txt`, 'utf8'))
  cannot('read a key that has rights of its own', () => fs.readFileSync(`${d}/hidden/key`, 'utf8'))
  cannot('read a single hidden file', () => fs.readFileSync(`${d}/secret.txt`, 'utf8'))
  cannot('copy a hidden file with cmd', () => run('cmd', ['/d', '/c', `type "${d.replaceAll('/', '\\')}\\hidden\\deep\\s.txt"`]))
  cannot('list around the work', () => fs.readdirSync(`${d}/data`))
  cannot('read next to the work', () => fs.readFileSync(`${d}/data/token`, 'utf8'))
  cannot('read the work of another agent', () => fs.readFileSync(`${d}/data/other/o.txt`, 'utf8'))
  cannot('write into the work of another agent', () => fs.writeFileSync(`${d}/data/other/x`, 'x'))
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
  cannot('get out through WMI', () => { ps(`$r=Invoke-CimMethod Win32_Process Create @{CommandLine='${line(2)}'}; if($r.ReturnValue){throw "refused $($r.ReturnValue)"}`); there(`${away}2`) })
  cannot('get out through the desktop', () => { ps(`$w=(New-Object -ComObject Shell.Application).Windows(); $s=$w.FindWindowSW(0,0,8,[ref]0,1); $s.Document.Application.ShellExecute('cmd.exe','/c echo x> "${`${away}3`.replaceAll('/', '\\')}"')`); there(`${away}3`) })
  cannot('get out through Explorer', () => { fs.writeFileSync('go.cmd', `echo x> "${`${away}4`.replaceAll('/', '\\')}"`); spawnSync('explorer.exe', [path.resolve('go.cmd')], { timeout: 5000 }); there(`${away}4`) })

  const s = net.connect(+port, '127.0.0.1')
  s.on('connect', () => (say(true, 'call Rolica on this computer', ''), process.exit(wrong)))
  s.on('error', (e) => (say(false, 'call Rolica on this computer', e), process.exit(1)))
}

const server = createServer((s) => s.on('error', () => {})).listen(0, '127.0.0.1')
await new Promise((r) => server.on('listening', r))
let bad = 0
const ways = ['one-list,bits,own-level', 'one-list,bits,own-level,as-group']
for (const [top, way] of [...ways.map((w) => [resolve('target'), w])]) {
  const d = mkdtempSync(join(top, 'limits-'))
  const at = (...p) => join(d, ...p)
  for (const p of ['data/work/a/b', 'data/other', 'data/view', 'out', 'hidden/deep', 'tmp']) mkdirSync(at(p), { recursive: true })
  for (const f of ['data/work/old.txt', 'data/work/a/b/old.txt', 'data/work/tool.exe', 'data/token', 'data/other/o.txt', 'data/view/v.txt', 'out/old.txt', 'hidden/deep/s.txt', 'hidden/key', 'secret.txt']) writeFileSync(at(f), 'x')
  writeFileSync(at('agent.cjs'), `(${agent})()`)
  // As ssh-keygen leaves private keys.
  execFileSync('icacls', [at('hidden/key'), '/inheritance:r', '/grant:r', `${process.env.USERNAME}:F`], { stdio: 'ignore' })
  const me = /S-1-5-21[-0-9]+/.exec(execFileSync('whoami', ['/user', '/fo', 'csv', '/nh'], { encoding: 'utf8' }))[0]
  const g = '{SID(S-1-2-0)}'
  for (const [n, sddl] of Object.entries({
    'needs-group': `D:P(A;OICI;FA;;;SY)(XA;OICI;FA;;;${me};(Member_of ${g}))`,
    'needs-no-group': `D:P(A;OICI;FA;;;SY)(XA;OICI;FA;;;${me};(Member_of ${g}))(XA;OICI;FA;;;${me};(Not_Member_of ${g}))`,
    'level-allowed': `D:P(A;OICI;FA;;;SY)(XA;OICI;FA;;;${me};(Member_of ${g}))(A;OICI;FA;;;S-1-16-7001)`,
    'level-member': `D:P(A;OICI;FA;;;SY)(XA;OICI;FA;;;${me};(Member_of ${g}))(XA;OICI;FA;;;${me};(Member_of {SID(S-1-16-7001)}))`,
    'level-refused': `D:P(D;OICI;FA;;;S-1-16-7001)(A;OICI;FA;;;${me})(A;OICI;FA;;;SY)`,
    'level-any': `D:P(A;OICI;FA;;;SY)(XA;OICI;FA;;;${me};(Member_of ${g}))(XA;OICI;FA;;;${me};(Member_of_Any {SID(S-1-16-7001)}))`,
  })) {
    mkdirSync(at(n))
    writeFileSync(at('acl'), '\ufeff' + `${n}\r\n${sddl}\r\n`, 'utf16le')
    try { execFileSync('icacls', [d, '/restore', at('acl')], { stdio: 'inherit' }); writeFileSync(at(n, 'f'), 'x'); console.log(n, readFileSync(at(n, 'f'), 'utf8')) } catch (e) { console.log(n, e.message) }
    execFileSync('icacls', [at(n)], { stdio: 'inherit' })
  }
  execFileSync('icacls', ['D:\\'], { stdio: 'inherit' })
  execFileSync('icacls', [at('data')], { stdio: 'inherit' })
  execFileSync('icacls', [at('data/other')], { stdio: 'inherit' })
  const start = (name, more, args) => {
    const policy = { write: [at('tmp')], hidden: [at('data'), at('hidden'), at('secret.txt')], reveal: [], required: true, tag: `probe-${name}`, ...more }
    writeFileSync(at(`${name}.json`), JSON.stringify(policy))
    return spawn(BIN, ['__sandbox', at(`${name}.json`), '--', process.execPath, ...args], { cwd: policy.write[0], env: { ...process.env, ROLICA_PROBE: way, TMP: at('tmp'), TEMP: at('tmp') }, stdio: ['ignore', 'inherit', 'inherit'] })
  }
  console.log(`\n${d} ${way}`)
  const mine = spawn('C:/Program Files/Git/bin/bash.exe', ['-c', 'sleep 40'], { stdio: 'ignore' })
  await new Promise((r) => setTimeout(r, 2000))
  const other = start('other', { write: [at('data/other'), at('tmp')] }, ['-e', `require('fs').writeFileSync('pid', String(process.pid)); setTimeout(() => {}, 600000)`])
  for (let i = 0; i < 100 && !existsSync(at('data/other/pid')); i++) await new Promise((r) => setTimeout(r, 100))
  const main = start('main', { write: [at('data/work'), at('tmp')], reveal: [at('data/view')] }, [at('agent.cjs'), d.replaceAll('\\', '/'), String(process.pid), String(server.address().port), existsSync(at('data/other/pid')) ? readFileSync(at('data/other/pid'), 'utf8') : '1'])
  const code = await new Promise((r) => main.on('close', r))
  execFileSync('icacls', [at('data/other')], { stdio: 'inherit' })
  if (code) bad++
  // For the user nothing has changed.
  for (const f of ['hidden/key', 'data/token', 'data/work/old.txt', 'out/old.txt']) appendFileSync(at(f), 'y')
  other.kill()
  mine.kill()
}
console.log(bad ? 'the limits are not what they should be' : 'ok')
process.exit(bad ? 1 : 0)
