// Whether the page opens in Safari, which asks macOS where a host name leads.
//
//   sudo safaridriver --enable && node tests/safari.mjs target/debug/rolica
import { execFileSync, spawn } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const BIN = resolve(process.argv[2])
const home = mkdtempSync(join(tmpdir(), 'safari-'))
const env = { ...process.env, HOME: home, ROLICA_HOME: join(home, 'rolica'), ROLICA_PORT: '4789' }
const rolica = (...args) => execFileSync(BIN, args, { env, encoding: 'utf8' }).trim()
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const driver = spawn('safaridriver', ['-p', '4790'], { stdio: 'inherit' })
const ask = async (method, path, body) => {
  const r = await fetch(`http://127.0.0.1:4790${path}`, { method, body: body && JSON.stringify(body), headers: { 'content-type': 'application/json' } })
  const { value } = await r.json()
  if (value?.error) throw new Error(`${path}: ${value.error}: ${value.message}`)
  return value
}
let session = ''
let text = ''
try {
  const link = rolica('up', '--no-open')
  console.log(link.split('/login')[0])
  await sleep(1500)
  session = `/session/${(await ask('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'safari' } } })).sessionId}`
  await ask('POST', `${session}/url`, { url: link })
  for (let i = 0; i < 60 && !text.includes('Chào mừng bạn đến với Rolica'); i++) {
    await sleep(500)
    text = await ask('POST', `${session}/execute/sync`, { script: 'return document.body.innerText', args: [] })
  }
} catch (e) {
  text = String(e)
} finally {
  if (session) await ask('DELETE', session).catch(() => {})
  driver.kill()
  rolica('stop')
  rmSync(home, { recursive: true, force: true })
}
const ok = text.includes('Chào mừng bạn đến với Rolica')
console.log(ok ? 'ok: Safari shows the page' : `Safari shows: ${text.slice(0, 600)}`)
process.exit(ok ? 0 : 1)
