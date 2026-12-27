// The way of somebody who has never used a computer, from the first window to a finished letter.
//
//   node tests/newcomer.mjs target/debug/rolica [FOLDER FOR PICTURES] [beginner|newer]
//
// Three worlds of their own: a machine with neither an AI nor internet, one with a scripted team, and one
// where a newer Rolica comes out and Rolica is taken off again.
// Every screen is pressed like a person would, then measured in light, dark and phone size: names of
// buttons, contrast, sizes, sideways scrolling and words that only programmers know. Needs Chrome.
import { spawn, execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const BIN = resolve(process.argv[2] ?? 'target/debug/rolica')
const PICTURES = process.argv[3] && resolve(process.argv[3])
/** Only one half of it, so that both can run at the same time. */
const PART = process.argv[4]
const root = mkdtempSync(join(tmpdir(), 'newcomer-'))
const bad = []
const wrong = (s) => (bad.push(s), console.log(`  ✗ ${s}`))
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const free = () => new Promise((r) => { const s = createServer().listen(0, '127.0.0.1', () => { const { port } = s.address(); s.close(() => r(port)) }) })

// ---- a world ------------------------------------------------------------

/** Nothing leaves this machine: every address outside goes to a port where nobody answers. */
const nowhere = { HTTPS_PROXY: 'http://127.0.0.1:9', HTTP_PROXY: 'http://127.0.0.1:9', ALL_PROXY: 'http://127.0.0.1:9', NO_PROXY: '127.0.0.1,localhost' }
const servers = []
async function world(name, config, files = {}, installed = '') {
  const dir = join(root, name)
  const port = await free()
  for (const d of ['home', 'rolica/config', 'fake']) mkdirSync(join(dir, d), { recursive: true })
  for (const [f, t] of Object.entries(files)) writeFileSync(join(dir, f), t)
  writeFileSync(join(dir, 'rolica/config/config.toml'), `port = ${port}\nnotify = false\nlearn_roles = false\nkey_in_file = true\n${config(dir)}`)
  const env = { PATH: '/usr/bin:/bin', LANG: 'C.UTF-8', HOME: join(dir, 'home'), ROLICA_HOME: join(dir, 'rolica'), ...nowhere, ...(installed && { ROLICA_FROM: `file://${installed}` }) }
  if (installed) {
    // The one that runs is the one in its place, as after a real installation. What takes over from it is ended by its own command.
    execFileSync(BIN, ['install'], { env, stdio: 'ignore' })
    const exe = join(dir, 'home/.local/bin/rolica')
    servers.push({ kill: () => existsSync(exe) && execFileSync(exe, ['stop'], { env, stdio: 'ignore' }) })
    servers.push(spawn(exe, ['serve'], { env, stdio: 'ignore' }))
  } else servers.push(spawn(BIN, ['serve'], { env, stdio: 'ignore' }))
  const token = () => readFileSync(join(dir, 'rolica/data/user.token'), 'utf8').trim()
  const api = async (path, body = {}) => (await fetch(`http://127.0.0.1:${port}${path}`, { method: 'POST', body: JSON.stringify(body), headers: { authorization: `Bearer ${token()}`, 'content-type': 'application/json' } })).json()
  for (let i = 0; ; i++) {
    try { await api('/api/ticket'); break } catch (e) { if (i > 100) throw e }
    await sleep(100)
  }
  return async () => (await api('/api/ticket')).url
}

// The team works in English, and says next to it what the user reads.
const report = (r) => ({ mcp: ['submit_report', { status: 'done', ...r }] })
const both = (key, en, vi) => ({ [key]: en, [`${key}_local`]: vi })
const task = (key, title, about, role, depends_on, files) => ({ key, ...both('title', ...title), about_local: about, role, depends_on, files, difficulty: key === 'write' ? 'normal' : 'easy', brief: 'Do exactly what the user wants, in a warm tone.' })
const LETTER = '# Thư mời họp phụ huynh\n\nKính gửi quý phụ huynh,\n\nTrân trọng kính mời quý phụ huynh tới dự buổi họp vào **8 giờ sáng Chủ nhật**.\n'
const TEAM = [
  { match: 'Translate each string into', steps: [{ words: { 'The letter of half a page is written, with the day, the time and the room.': 'Đã viết lá thư mời nửa trang, có ngày giờ và phòng họp.' } }] },
  { match: '# Task: Write the letter', times: 1, steps: [{ crash: true }] },
  { match: '# Task: Write the letter', steps: [{ sleep: 1500 }, { write: ['thu-moi.md', LETTER] }, report(both('summary', 'The letter of half a page is written, with the day, the time and the room.', 'Đã viết xong lá thư mời.'))] },
  { match: '# Task: Proofread', steps: [{ sleep: 500 }, report({ ...both('summary', 'The letter has the day and the time, and there are no spelling mistakes.', 'Lá thư đủ ngày giờ, không có lỗi chính tả.'), verdict: 'pass' })] },
  { match: 'All tasks of', steps: [{ mcp: ['submit_for_review', { mission_id: '$mission', summary: 'Lá thư mời họp phụ huynh đã xong.', how_to_test: 'Mở lá thư và đọc lại ngày giờ.' }] }, { say: 'Mời bạn xem.' }] },
  { match: 'Chủ nhật', steps: [{ mcp: ['propose_plan', { ...both('title', "Invitation to the parents' meeting", 'Thư mời họp phụ huynh'), ...both('goal', 'A letter of half a page that invites the parents to the meeting at 8 in the morning on Sunday.', 'Một lá thư nửa trang mời phụ huynh họp lúc 8 giờ sáng Chủ nhật.'), tasks: [task('write', ['Write the letter', 'Viết lá thư'], 'Viết lá thư nửa trang, giọng ấm áp.', 'writer', [], ['thu-moi.md']), task('proof', ['Proofread the letter', 'Đọc soát lá thư'], 'Đọc lại để không còn lỗi.', 'reviewer', ['write'], [])] }] }, { say: 'Kế hoạch đây ạ.' }] },
  { match: 'Message from the user', steps: [{ mcp: ['ask_user', { question: 'Buổi họp diễn ra khi nào?', options: ['8 giờ sáng Chủ nhật', '19 giờ thứ Sáu'] }] }, { say: 'Tôi cần biết ngày giờ.' }] },
]
const team = (d) => `official_only = false\nallow_unsandboxed = true\nleader_harnesses = ["claude"]
[harness.claude]\nprotocol = "acp"\ncommand = ${JSON.stringify(BIN)}\nargs = ["__fake-agent", ${JSON.stringify(join(d, 'fake/script.json'))}]
max_access = "write"\nlogin_check = ["--version"]\nstate_dirs = [${JSON.stringify(join(d, 'fake'))}]
${['codex', 'opencode', 'copilot', 'agy'].map((h) => `[harness.${h}]\nenabled = false\n`).join('')}`

// ---- a browser ----------------------------------------------------------

const chrome = spawn(process.env.CHROME ?? 'google-chrome', ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${join(root, 'chrome')}`, '--no-first-run', '--lang=vi', ...(process.env.CI ? ['--no-sandbox'] : []), 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] })
const address = await new Promise((r, no) => {
  chrome.on('error', no)
  chrome.stderr.on('data', (d) => { const m = `${d}`.match(/ws:\/\/\S+/); if (m) r(m[0]) })
})
const page = (await (await fetch(`http://127.0.0.1:${new URL(address).port}/json`)).json()).find((t) => t.type === 'page')
const ws = new WebSocket(page.webSocketDebuggerUrl)
await new Promise((r) => (ws.onopen = r))
let n = 0
const waiting = new Map()
ws.onmessage = (e) => {
  const m = JSON.parse(e.data)
  if (m.id) waiting.get(m.id)?.(m)
  else if (m.method === 'Runtime.exceptionThrown') wrong(`the page broke: ${m.params.exceptionDetails.exception?.description ?? ''}`)
}
const send = (method, params = {}) => new Promise((r) => { waiting.set(++n, r); ws.send(JSON.stringify({ id: n, method, params })) })
const js = async (expression) => (await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })).result?.result?.value
const size = (width, height, mobile = false) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile })
const theme = (value, motion = 'reduce') => send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value }, { name: 'prefers-reduced-motion', value: motion }] })
const text = () => js('document.body.innerText')
let presses = 0
/** Press what a person sees under these words. */
async function press(words) {
  const at = await js(`(() => {
    for (const e of document.querySelectorAll('button,a,[role=button]')) {
      if (!e.getClientRects().length || e.disabled || !(e.innerText + ' ' + e.title + ' ' + (e.ariaLabel ?? '')).includes(${JSON.stringify(words)})) continue
      e.scrollIntoView({ block: 'center' })
      const r = e.getBoundingClientRect(), p = [r.x + r.width / 2, r.y + r.height / 2]
      if (e.contains(document.elementFromPoint(...p))) return p
    }
    return null
  })()`)
  if (!at) return wrong(`nothing to press called "${words}"`)
  presses++
  for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, x: at[0], y: at[1], button: 'left', clickCount: 1 })
  await sleep(600)
}
/** `held`: 1 Alt, 2 Ctrl. */
async function key(k, code, held = 0) {
  const o = { key: k, code: k, modifiers: held, windowsVirtualKeyCode: code, ...(k === 'Enter' ? { text: '\r' } : {}) }
  await send('Input.dispatchKeyEvent', { type: 'keyDown', ...o })
  await send('Input.dispatchKeyEvent', { type: 'keyUp', ...o })
  await sleep(60)
}
const mouse = (type, x, y, more = {}) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, ...more })
const middle = (what) => js(`(() => { const r = document.querySelector(${JSON.stringify(what)})?.getBoundingClientRect(); return r && [r.x + r.width / 2, r.y + r.height / 2, r.width, r.height] })()`)
/** Take the edge of a panel and pull it, a little at a time. */
async function pull(what, dx, dy = 0) {
  const at = await middle(what)
  if (!at) return wrong(`no edge ${what}`)
  await mouse('mousePressed', at[0], at[1])
  for (let i = 1; i <= 10; i++) await mouse('mouseMoved', at[0] + (dx * i) / 10, at[1] + (dy * i) / 10)
  await mouse('mouseReleased', at[0] + dx, at[1] + dy)
  await sleep(400)
}
const shot = async (name) => PICTURES && writeFileSync(join(PICTURES, `${name}.png`), Buffer.from((await send('Page.captureScreenshot')).result.data, 'base64'))
async function sees(words, ms = 20000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) if ((await text()).includes(words)) return
  wrong(`never saw "${words}"; the page says: ${(await text()).replace(/\n+/g, ' | ').slice(0, 600)}`)
}
const open = async (link) => (await send('Page.navigate', { url: await link() }), await sleep(1500))

// ---- what is measured ----------------------------------------------------

/** Runs inside the page. */
function measure(allowed) {
  document.querySelectorAll('details:not([open])').forEach((d) => (d.open = true))
  const seen = (e) => {
    const r = e.getBoundingClientRect(), s = getComputedStyle(e)
    return r.width > 1 && r.height > 1 && s.visibility !== 'hidden' && !e.closest('[aria-hidden="true"],[inert]')
  }
  const cv = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
  const rgba = (c) => (cv.clearRect(0, 0, 1, 1), (cv.fillStyle = c), cv.fillRect(0, 0, 1, 1), ((d) => [d[0], d[1], d[2], d[3] / 255])(cv.getImageData(0, 0, 1, 1).data))
  const over = (a, b) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3])).concat(1)
  const ground = (e) => {
    const all = []
    for (; e; e = e.parentElement) {
      const c = rgba(getComputedStyle(e).backgroundColor)
      if (c[3] > 0) all.push(c)
      if (c[3] > 0.99) break
    }
    return all.reduceRight((b, c) => over(c, b), [255, 255, 255, 1])
  }
  const light = (c) => c.slice(0, 3).map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0)
  const name = (e) => [e.ariaLabel, e.title, e.textContent, ...[...(e.labels ?? [])].map((l) => l.textContent), e.placeholder].some((x) => x?.trim())
  const what = (e) => `${e.tagName.toLowerCase()}.${e.classList[0] ?? ''} "${(e.innerText || e.ariaLabel || e.title || '').trim().slice(0, 30)}"`
  const out = []
  if (document.documentElement.scrollWidth > innerWidth + 1) out.push('scrolls sideways')
  const app = document.getElementById('app'), wide = () => document.querySelector('.rail')?.getBoundingClientRect().width, was = wide()
  app.style.containerType = 'normal'
  void app.offsetWidth
  app.style.containerType = ''
  if (wide() !== was) out.push('laid out for another size of the text')
  for (const e of document.querySelectorAll('button,a[href],input,select,textarea,summary')) {
    if (!seen(e)) continue
    if (!name(e)) out.push(`no name: ${what(e)}`)
    const at = e.getBoundingClientRect()
    if ((at.right > innerWidth + 1 || at.left < -1) && !e.closest('.flow')) out.push(`sticks out of the window: ${what(e)}`)
    if (e.disabled) continue
    const r = (e.closest('label') ?? e).getBoundingClientRect()
    if (r.height < 24 || r.width < 24) out.push(`too small to hit: ${what(e)} ${Math.round(r.width)}x${Math.round(r.height)}`)
  }
  const JARGON = /(?<![\p{L}\d_.-])(token|mcp|cli|commit|merge|branch|worktree|diff|repo|prompt|skill|plugin|server|hook|json|api|quota|harness|agent|session|git|sandbox|model|log|script|config|webhook|error|failed|null|undefined|os error)s?(?![\p{L}\d_-])/giu
  const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
  while (walk.nextNode()) {
    const t = walk.currentNode.textContent.trim(), e = walk.currentNode.parentElement
    if (!t || !seen(e) || e.closest('script,style,option,pre,code')) continue
    let shown = 1
    for (let p = e; p; p = p.parentElement) shown *= +getComputedStyle(p).opacity
    const s = getComputedStyle(e), px = parseFloat(s.fontSize), b = ground(e), a = light(over(rgba(s.color), b)), z = light(b)
    const k = (Math.max(a, z) + 0.05) / (Math.min(a, z) + 0.05), big = px >= 24 || (px >= 18.6 && +s.fontWeight >= 700)
    if (!e.closest(':disabled') && shown > 0.6 && k < (big ? 3 : 4.5)) out.push(`hard to read: "${t.slice(0, 40)}" ${k.toFixed(2)}`)
    const q = document.createRange()
    q.selectNodeContents(walk.currentNode)
    const words = t.split(/\s+/).length, lines = new Set([...q.getClientRects()].map((r) => Math.round(r.top))).size
    if (words > 3 && lines > 0.8 * words) out.push(`squeezed: "${t.slice(0, 40)}" in ${lines} lines`)
    if (px < 12 && t.length > 2) out.push(`tiny: "${t.slice(0, 40)}" ${px}px`)
    for (const m of t.matchAll(JARGON)) if (!allowed.includes(m[1].toLowerCase())) out.push(`only programmers know "${m[0]}": ${t.slice(0, 80)}`)
  }
  return [...new Set(out)]
}
let screens = 0
async function look(name, allowed = []) {
  console.log(name)
  for (const [w, h, mode] of [[1280, 800, 'light'], [1280, 800, 'dark'], [390, 800, 'light']]) {
    await size(w, h, w < 500)
    await theme(mode)
    await sleep(350)
    screens++
    const label = w < 500 ? 'phone' : mode
    for (const b of (await js(`(${measure})(${JSON.stringify(allowed)})`)) ?? ['could not be measured']) wrong(`${name}, ${label}: ${b}`)
    if (PICTURES) writeFileSync(join(PICTURES, `${name}-${label}.png`), Buffer.from((await send('Page.captureScreenshot')).result.data, 'base64'))
  }
  await size(1280, 800)
  await theme('light')
  await sleep(200)
}

// ---- the way -------------------------------------------------------------

async function beginner() {
  const bare = await world('bare', () => '')
  await open(bare)
  await sees('Chào mừng bạn đến với Rolica')
  await look('01-welcome')
  await press('OpenCode')
  await press('Cài tất cả giúp tôi')
  await sees('Chưa cài xong')
  await sees('Máy không vào được mạng')
  if ((await text()).includes('sẵn sàng')) wrong('it says ready although nothing could be installed')
  await look('02-no-internet')
  await press('Quay lại')
  await press('Để sau')
  await sees('Đội chưa có trợ lý AI nào')
  await look('03-no-assistant')
  await press('Viết giúp một lá thư')
  await press('Giao việc')
  await sees('Đội chưa có trợ lý AI nào để làm việc')
  await look('04-held')
  await press('Cài trợ lý')
  await sees('Chào mừng bạn đến với Rolica')

  const link = await world('team', team, { 'fake/script.json': JSON.stringify(TEAM) })
  await open(link)
  await sees('Bạn muốn đội làm gì?')
  presses = 0
  await look('05-home')
  await press('Viết giúp một lá thư')
  await press('Giao việc')
  await sees('Buổi họp diễn ra khi nào?')
  await look('06-question')
  await press('8 giờ sáng Chủ nhật')
  await sees('Đồng ý, bắt đầu')
  await sees('Một lá thư nửa trang mời phụ huynh')
  await look('07-plan')
  await press('Đồng ý, bắt đầu')
  await sees('sẽ tự làm lại')
  await look('08-trying-again')
  await sees('Đã làm xong, mời bạn xem', 90000)
  await look('09-done')
  // Hands: edges are pulled, keys pressed and files dropped, with everything moving as it does for most people.
  await theme('light', 'no-preference')
  const wide = async (what) => Math.round((await middle(what))?.[2] ?? 0)
  const about = (what, is, should) => Math.abs(is - should) > 3 && wrong(`${what}: ${is} instead of ${should}`)
  await sleep(300)
  const [rail, side] = [await wide('.rail'), await wide('.side')]
  await pull('.hold > .grip', 70)
  about('the sidebar pulled wider', await wide('.rail'), rail + 70)
  await pull('.side > .grip', -90)
  about('the conversation pulled wider', await wide('.side'), side + 90)
  await press('Thời gian')
  const under = (await middle('.under'))?.[3]
  await pull('.under > .grip', 0, -60)
  about('the panel below pulled higher', (await middle('.under'))?.[3], under + 60)
  await js(`document.querySelector('.under .lane').click()`)
  await sleep(500)
  const step = await wide('aside')
  await pull('aside > .grip', 40)
  about('the details pulled narrower', await wide('aside'), step - 40)
  await shot('18-pulled')
  await key('Escape', 27)
  await sleep(400)
  if (await js(`!!document.querySelector('aside')`)) wrong('Esc does not close the details')
  presses -= 1 // to look at the time is no part of the way
  await theme('light')
  await press('Xem kết quả')
  await sees('Kính gửi quý phụ huynh')
  await look('10-result')
  await press('Nhận kết quả')
  await sees('Kết quả đã nằm trong')
  await look('11-accepted')
  console.log(`from the wish to the letter: ${presses} presses`)
  if (presses > 6) wrong(`the way took ${presses} presses`)
  await press('Hoàn tác')
  await press('Bấm lần nữa để hoàn tác')
  await sees('Bạn đã hoàn tác kết quả này')
  await press('Đóng')
  await press('Trang chủ')
  await press('Thêm dự án')
  await sees('Dự án tên là gì?')
  await look('12-new-project', ['git'])
  await send('Input.insertText', { text: 'Đám cưới' })
  await press('Tạo dự án')
  await sees('Bạn muốn đội làm gì trong Đám cưới?')
  await look('13-project')
  // A second conversation, found again, put away and brought back.
  await press('Cuộc trò chuyện mới trong Đám cưới')
  await send('Input.insertText', { text: 'Lên danh sách khách mời' })
  await press('Giao việc')
  await sees('Buổi họp diễn ra khi nào?')
  await look('13-side-by-side')
  await press('Tất cả cuộc trò chuyện')
  await sees('Thư mời họp phụ huynh')
  await send('Input.insertText', { text: 'phụ huynh' })
  await sleep(700)
  await look('13-found')
  await open(link)
  await press('Lên danh sách khách mời')
  await press('Thêm thao tác cho “Lên danh sách khách mời”')
  await look('13-menu')
  await press('Cất đi')
  await sees('Đã cất.')
  await press('Tất cả cuộc trò chuyện')
  await js(`[...document.querySelectorAll('[role=tab]')].at(-1).click()`)
  await sees('Lên danh sách khách mời')
  await look('13-put-away')
  const more = async (title, what) => (await press(`Thêm thao tác cho “${title}”`), await press(what))
  await more('Lên danh sách khách mời', 'Lấy lại')
  await more('Lên danh sách khách mời', 'Đổi tên')
  await send('Input.insertText', { text: 'Khách mời' })
  await key('Enter', 13)
  await sees('Khách mời')
  await more('Khách mời', 'Ghim lên đầu')
  await sees('Đã ghim')
  await more('Khách mời', 'Nói tiếp trong một bản sao')
  await sees('Đây là bản sao của')
  await press('Cách sắp xếp danh sách')
  await press('Ngày')
  await sees('Hôm nay')
  await look('13-by-date')
  await more('Khách mời (bản sao)', 'Xoá')
  await press('Bấm lần nữa để xoá hẳn')
  if ((await text()).includes('(bản sao)')) wrong('the copy is still there')
  await press('Cách sắp xếp danh sách')
  await press('Dự án')
  // These pages name products and what their makers count in.
  await press('Đội ngũ')
  await look('14-team')
  await press('Kho công cụ')
  await sees('Rolica gợi ý')
  await look('15-tools', ['mcp', 'cli', 'token', 'api'])
  await press('Tài khoản AI')
  await look('16-accounts', ['git', 'token'])
  await press('Cài đặt')
  await look('17-settings')

  // The same hands on the keyboard, and with files.
  await theme('light', 'no-preference')
  await open(link)
  about('the sidebar after a new start', await wide('.rail'), rail + 70)
  await key('b', 66, 2)
  await sleep(500)
  if ((await wide('.rail')) > 70) wrong('Ctrl B does not shrink the sidebar')
  await shot('18-slim')
  await key('b', 66, 2)
  await sleep(500)
  const [x, y] = (await middle('.hold > .grip')) ?? []
  for (const clickCount of [1, 2]) for (const t of ['mousePressed', 'mouseReleased']) await mouse(t, x, y, { clickCount })
  await sleep(500)
  about('the sidebar set back', await wide('.rail'), rail)
  await key('k', 75, 2)
  await sleep(300)
  await look('18-commands')
  await theme('light', 'no-preference')
  await send('Input.insertText', { text: 'thu moi hop' })
  await sleep(500)
  await shot('18-commands-found')
  await key('Enter', 13)
  await sleep(900)
  if (!(await js(`!!document.querySelector('.chat')`))) wrong('the found conversation does not open')
  await key('/', 191, 2)
  await sees('Phím tắt')
  await look('18-keys')
  await theme('light', 'no-preference')
  await key('Escape', 27)
  await sleep(400)
  if (await js(`!!document.querySelector('dialog')`)) wrong('the window with the keys stays')
  const was = await js(`document.querySelector('.rail .on[data-chat]')?.dataset.chat`)
  await key('ArrowDown', 40, 1)
  await sleep(500)
  if ((await js(`document.querySelector('.rail .on[data-chat]')?.dataset.chat`)) === was) wrong('Alt ↓ stays where it is')
  // A file goes along with a message, and what is not sent yet is still there after a new start.
  await js(`(() => {
    const t = new DataTransfer()
    t.items.add(new File(['ten,so'], 'khach-moi.csv', { type: 'text/csv' }))
    for (const type of ['dragover', 'drop']) document.querySelector('.chat textarea').dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: t }))
  })()`)
  await sees('khach-moi.csv')
  await js(`document.querySelector('.chat textarea').focus()`)
  await send('Input.insertText', { text: 'Xem giúp danh sách này' })
  await sleep(600)
  await look('18-attached')
  await theme('light', 'no-preference')
  await js(`document.querySelector('.chat textarea').focus()`)
  await key('Enter', 13)
  await sleep(300)
  await shot('18-thinking')
  await sees('khach-moi.csv')
  await send('Input.insertText', { text: 'chưa gửi' })
  await sleep(600)
  await open(link)
  await key('ArrowDown', 40, 1)
  await key('ArrowUp', 38, 1)
  if (!(await js(`localStorage.drafts ?? ''`)).includes('chưa gửi')) wrong('what was not sent is gone')
  const row = await middle('.rail [data-chat]')
  for (const t of ['mousePressed', 'mouseReleased']) await mouse(t, row[0], row[1], { button: 'right', buttons: 2 })
  await sleep(400)
  if (!(await js(`!!document.querySelector('[popover]:popover-open')`))) wrong('the right button shows nothing')
  await shot('18-right')
  await key('Escape', 27)
  await sleep(300)
  // A narrow window: the sidebar comes over the page and goes again.
  await size(390, 800, true)
  await sleep(300)
  await press('Hiện thanh bên')
  await look('18-over')
  await size(1280, 800)
  await theme('light')

  // For eyes that need large letters: the same pages, also as they come up the next time.
  for (const percent of [160, 250]) {
    await js(`fetch('/api/do/settings.set', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ key: 'text_size', value: ${percent} }) }).then((r) => r.status)`)
    await open(link)
    if (Math.abs(parseFloat(await js('getComputedStyle(document.documentElement).fontSize')) - 0.14 * percent) > 0.01) wrong(`the text did not become ${percent}% large`)
    await look(`${percent}-home`)
    await press('Tất cả cuộc trò chuyện')
    await look(`${percent}-talks`)
    await press('Thư mời họp phụ huynh')
    await look(`${percent}-work`)
    for (const [page, name, allowed] of [['Đội ngũ', 'team'], ['Kho công cụ', 'tools', ['mcp', 'cli', 'token', 'api']], ['Tài khoản AI', 'accounts', ['git', 'token']], ['Cài đặt', 'settings']]) {
      await press(page)
      await look(`${percent}-${name}`, allowed)
    }
  }
  await js(`fetch('/api/do/settings.set', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ key: 'text_size', value: 100 }) }).then((r) => r.status)`)

  // The same wish without a mouse: every stop shows where it is, and Enter sends.
  await open(link)
  for (let i = 0; i < 24; i++) {
    await key('Tab', 9)
    const lost = await js(`(() => {
      const e = document.activeElement
      if (e === document.body) return ''
      for (let p = e; p && p !== document.body; p = p.parentElement) {
        const s = getComputedStyle(p)
        if ((s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) >= 2) || p.matches('.box:focus-within')) return ''
        if (p === e.parentElement?.parentElement) break
      }
      return (e.innerText || e.ariaLabel || e.tagName).slice(0, 40)
    })()`)
    if (lost) wrong(`no sign of where the keyboard is: ${lost}`)
  }
  await open(link)
  await send('Input.insertText', { text: 'Viết giúp tôi một lá thư cảm ơn' })
  await key('Enter', 13)
  await sees('Viết giúp tôi một lá thư cảm ơn')
  await sees('Buổi họp diễn ra khi nào?')

  // Without its last assistant the app is still there, and says what to do.
  await press('Tài khoản AI')
  await sleep(500)
  await js(`document.querySelector('main summary').click()`)
  await sleep(300)
  await press('Tạm không dùng')
  await press('Trang chủ')
  await sees('Mọi trợ lý AI đều đang tắt.')
  await look('19-switched-off')
}

/** A newer one comes out, and then Rolica is taken off. (The same program under another number; only on Linux, where that needs no new signature.) */
async function newer() {
  const now = execFileSync(BIN, ['--version'], { encoding: 'utf8' }).trim().split(' ')[1], next = '1.9.0'
  const pkg = join(root, 'pkg'), file = `rolica-${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}-unknown-linux-musl.tar.gz`
  mkdirSync(pkg)
  writeFileSync(join(pkg, 'rolica'), readFileSync(BIN).toString('latin1').replaceAll(now, next), { encoding: 'latin1', mode: 0o755 })
  execFileSync('tar', ['czf', file, 'rolica'], { cwd: pkg })
  writeFileSync(join(pkg, 'SHA256SUMS'), execFileSync('sha256sum', [file], { cwd: pkg }))
  writeFileSync(join(pkg, 'VERSION'), `${next}\n`)
  const home = await world('change', team, { 'fake/script.json': JSON.stringify(TEAM) }, pkg)
  await open(home)
  await sees(`Cập nhật lên ${next}`)
  await send('Input.insertText', { text: 'đang viết dở' })
  await look('20-newer')
  await press('Cài đặt')
  await look('20-settings')
  await js(`[...document.querySelectorAll('button')].find((b) => b.innerText.includes('Gỡ…')).scrollIntoView({ block: 'center' })`)
  await sleep(300)
  await shot('20-settings-card')
  await press(`Cập nhật lên ${next}`)
  await sees('tự mở lại')
  await look('20-update')
  await press('Cập nhật ngay')
  await shot('20-updating')
  // The window comes back by itself, as the new one, on the page where it was.
  await sees(`Rolica ${next} đã sẵn sàng.`, 60000)
  await sees(`Phiên bản ${next}`)
  if ((await text()).includes('Cập nhật lên')) wrong('it still offers what is here already')
  await shot('20-updated')
  await press('Trang chủ')
  if ((await js(`document.querySelector('textarea[data-kept]')?.value`)) !== 'đang viết dở') wrong('what was being written is gone after the update')
  await press('Cài đặt')
  await press('Gỡ…')
  await sees('Giữ dữ liệu của tôi')
  if (!(await js(`document.querySelector('input[value=keep]').checked`))) wrong('keeping the data is not what is chosen at first')
  await look('21-uninstall')
  await js(`document.querySelector('input[value=delete]').click()`)
  await sleep(300)
  await look('21-uninstall-all')
  await press('Gỡ và xoá hết')
  await sees('Bấm lần nữa để xoá hết')
  await shot('21-uninstall-sure')
  const exe = join(root, 'change/home/.local/bin/rolica')
  if (!existsSync(exe)) wrong('one press deletes everything')
  await js(`document.querySelector('input[value=keep]').click()`)
  await sleep(300)
  await js(`[...document.querySelectorAll('dialog .btn.main')].at(-1).click()`)
  await sees('Đã gỡ Rolica khỏi máy này')
  await look('21-gone')
  for (let i = 0; i < 100 && existsSync(exe); i++) await sleep(100)
  if (existsSync(exe)) wrong('the program is still there')
  if (!existsSync(join(root, 'change/rolica/data/rolica.db'))) wrong('the data did not stay')
}

try {
  if (PICTURES) mkdirSync(PICTURES, { recursive: true })
  await send('Runtime.enable')
  await send('Page.enable')
  await size(1280, 800)
  await theme('light')
  if (PART !== 'newer') await beginner()
  if (PART !== 'beginner' && process.platform === 'linux') await newer()
} catch (e) {
  wrong(e.stack)
} finally {
  ws.close()
  chrome.kill()
  servers.forEach((s) => s.kill())
  await sleep(700)
  rmSync(root, { recursive: true, force: true, maxRetries: 5 })
}
console.log(bad.length ? `\n${bad.length} things would trip a newcomer` : `\nok: ${screens} screens measured`)
process.exit(bad.length ? 1 : 0)
