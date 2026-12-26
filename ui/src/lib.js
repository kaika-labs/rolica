import DOMPurify from 'dompurify'
import { marked } from 'marked'
import { lang, tr } from './lang.svelte.js'

marked.setOptions({ gfm: true, breaks: true })
DOMPurify.addHook('afterSanitizeAttributes', (n) => {
  if (n.tagName === 'A') {
    n.setAttribute('target', '_blank')
    n.setAttribute('rel', 'noreferrer noopener')
  }
})
/** Agents write this text, so it is sanitised and may not load anything from the network. */
export const md = (s) => DOMPurify.sanitize(marked.parse(s ?? ''), { FORBID_TAGS: ['img', 'style', 'form', 'input', 'svg', 'video', 'audio'], FORBID_ATTR: ['style'] })

/** Text for a single line, without the marks of Markdown. */
export const plain = (s) => (s ?? '').replace(/[*#`>|]/g, '').replace(/\s+/g, ' ').trim()

export const HARNESS = {
  claude: { name: 'Claude', maker: 'Anthropic', get account() { return tr`Claude account` }, color: 'light-dark(#a8431e, #f0936d)', mark: 'C' },
  codex: { name: 'Codex', maker: 'OpenAI', get account() { return tr`ChatGPT account` }, color: 'light-dark(#1c7350, #8fd3b0)', mark: 'X' },
  copilot: { name: 'GitHub Copilot', maker: 'GitHub', get account() { return tr`GitHub account` }, color: 'light-dark(#7446c9, #bfa5f5)', mark: 'P' },
  opencode: { name: 'OpenCode', maker: 'OpenCode', get account() { return tr`can be tried without an account` }, color: 'light-dark(#5e625c, #d5cfc4)', mark: 'O' },
  agy: { name: 'Antigravity', maker: 'Google', get account() { return tr`Google account` }, color: 'light-dark(#2563c0, #86b7f7)', mark: 'A' },
}
export const harness = (n) => HARNESS[n] ?? { name: n ?? '', maker: '', account: '', color: 'var(--dim)', mark: (n ?? '?')[0]?.toUpperCase() }

export const TASK = {
  pending: { get text() { return tr`Waiting` }, color: 'var(--dim)' },
  running: { get text() { return tr`Working` }, color: 'var(--run)' },
  integrating: { get text() { return tr`Being merged` }, color: 'var(--run)' },
  done: { get text() { return tr`Done` }, color: 'var(--ok)' },
  blocked: { get text() { return tr`Stuck` }, color: 'var(--bad)' },
  cancelled: { get text() { return tr`Dropped` }, color: 'var(--dim)' },
}
export const MISSION = {
  awaiting_approval: { get text() { return tr`Waits for you to approve the plan` }, color: 'var(--you-text)', yours: true },
  running: { get text() { return tr`The team is working` }, color: 'var(--run)' },
  wrapping_up: { get text() { return tr`Checking one last time` }, color: 'var(--run)' },
  in_review: { get text() { return tr`Waits for you to look at the result` }, color: 'var(--you-text)', yours: true },
  merging: { get text() { return tr`Taking the result over` }, color: 'var(--run)' },
  merged: { get text() { return tr`Result taken` }, color: 'var(--ok)' },
  rejected: { get text() { return tr`Dropped` }, color: 'var(--dim)' },
  cancelled: { get text() { return tr`Cancelled` }, color: 'var(--dim)' },
}
export const RUN = {
  running: { get text() { return tr`Working` }, color: 'var(--run)' },
  completed: { get text() { return tr`Done` }, color: 'var(--ok)' },
  failed: { get text() { return tr`Had an error` }, color: 'var(--bad)' },
  handed_off: { get text() { return tr`Handed to somebody else` }, color: 'var(--you-text)' },
  cancelled: { get text() { return tr`Stopped` }, color: 'var(--dim)' },
  interrupted: { get text() { return tr`Interrupted` }, color: 'var(--you-text)' },
}
export const ACCESS = {
  get read() { return [tr`Look only`, tr`Reads and finds out, changes nothing`] },
  get verify() { return [tr`Try things`, tr`Tries things in a copy of its own; every change is thrown away`] },
  get write() { return [tr`Create and change`, tr`Creates and changes files in a copy; you look before you take them`] },
}
export const KIND = {
  get mcp() { return [tr`Connections`, 'MCP server', 'link'] },
  get skill() { return [tr`Skills`, 'skill', 'skill'] },
  get plugin() { return [tr`Extensions`, 'plugin', 'box'] },
}
export const LEVELS = ['easy', 'normal', 'hard', 'hardest']
export const LEVEL = {
  get easy() { return tr`Easy` },
  get normal() { return tr`Normal` },
  get hard() { return tr`Hard` },
  get hardest() { return tr`Hardest` },
}
/** Levels of thinking to choose from when the maker does not tell. */
export const USUAL = ['low', 'medium', 'high', 'xhigh', 'max']
export const effortName = (e) => ({ none: tr`no thinking`, minimal: tr`minimal`, low: tr`low`, medium: tr`medium`, high: tr`high`, xhigh: tr`very high`, max: tr`highest`, ultra: tr`ultra` })[e] ?? e

const named = (o) => (!o.version || o.name.includes(o.version) ? o.name : `${o.line} ${o.version}`)
/** What people call this model of an assistant: "Opus 5.6". */
export const title = (h, id) => {
  const o = [...(h?.models ?? []), ...(h?.once ?? [])].find((o) => o.id === id)
  return o ? named(o) : (id ?? '')
}
/** "Opus 5.6, high, ultracode" */
export const withWhat = (name, effort, ultracode) => [name, effort && effortName(effort), ultracode && 'ultracode'].filter(Boolean).join(', ')
/** ok, unproven or gone, as in `src/models.rs`. */
export const standing = (h, id) => {
  const has = (l) => l?.includes(id)
  if (!id) return 'ok'
  if (has(h.bad) || has(h.refused)) return 'gone'
  if (!h.listed || has(h.proven) || h.models.some((o) => o.id === id)) return 'ok'
  return !h.free || h.once?.some((o) => o.id === id) ? 'gone' : 'unproven'
}
/** The models of an assistant by what they are called, each with its versions, the newest first. `model` is among them even when it is gone. */
export function group(h, model) {
  const lost = h.models.some((o) => o.id === model) ? null : h.once?.find((o) => o.id === model)
  const out = new Map()
  for (const o of [...h.models, ...(lost ? [{ ...lost, old: true }] : [])]) {
    const from = o.id.includes('/') ? o.id.split('/')[0] : ''
    const key = `${from}/${o.line.toLowerCase()}`
    if (!out.has(key)) out.set(key, { key, from, name: o.line, all: [], old: true })
    const g = out.get(key)
    g.all.push(o)
    g.old &&= !!o.old
  }
  const all = [...out.values()]
  const many = new Set(all.map((g) => g.from)).size > 1
  const num = (o) => o.version.split('.').map((n) => n.padStart(4, '0')).join('.')
  for (const g of all) {
    if (many && g.from) g.name = `${g.name} (${g.from})`
    // Two that share a number are told apart by their whole names.
    const twins = (o) => g.all.filter((x) => !x.latest && x.version === o.version).length > 1
    g.all = g.all.map((o) => ({ ...o, label: !o.version || twins(o) ? o.id.split('/').pop() : o.version })).sort((a, b) => !!b.latest - !!a.latest || num(b).localeCompare(num(a)))
  }
  return all
}
/** A part of OpenCode that has an account of its own. */
export const purse = (p) => ({ free: tr`Free models`, 'opencode-go/': 'OpenCode Go', 'opencode/': 'OpenCode Zen' })[p] ?? p.replace('/', '')
/** What a model costs, where one assistant has free ones and others. */
export const pays = (o) => ({ free: tr`free`, plan: tr`in your subscription`, paid: tr`pays for each use` })[o?.pays] ?? ''
export const windowName = (n) => {
  const known = { five_hour: tr`5 hours`, seven_day: tr`This week`, month: tr`This month` }
  if (known[n]) return known[n]
  const m = n.match(/^(five_hour|seven_day|month)_(.*)$/)
  if (m) return tr`${known[m[1]]}, only ${m[2].includes('/') ? purse(m[2]) : m[2]}`
  const min = +n.match(/^(\d+)m$/)?.[1]
  return !min ? n : min >= 2880 ? tr`${Math.round(min / 1440)} {0:day|days}` : min >= 120 ? tr`${Math.round(min / 60)} {0:hour|hours}` : tr`${min} {0:minute|minutes}`
}
export const left = (w) => Math.max(0, Math.floor(100 - w.used_percent))

export const open = (m) => !['merged', 'rejected', 'cancelled'].includes(m.status)
export const missionState = (m) => {
  if (m.undone) return { text: tr`Undone`, color: 'var(--dim)' }
  if (m.paused && ['running', 'wrapping_up'].includes(m.status)) return { text: tr`Paused`, color: 'var(--dim)' }
  if (m.status === 'in_review' && m.changes_requested) return { text: tr`The team is making your changes`, color: 'var(--run)' }
  return MISSION[m.status]
}

const IMAGE = /\.(png|jpe?g|gif|webp|svg|avif|bmp|ico)$/i
/** How a result file can be shown. */
export const fileKind = (p) =>
  IMAGE.test(p) ? 'image'
  : /\.html?$/i.test(p) ? 'web'
  : /\.pdf$/i.test(p) ? 'pdf'
  : /\.(md|markdown)$/i.test(p) ? 'doc'
  : /\.(csv|tsv)$/i.test(p) ? 'table'
  : /\.(mp4|webm|mov)$/i.test(p) ? 'video'
  : /\.(mp3|wav|ogg|m4a|flac)$/i.test(p) ? 'audio'
  : /\.(docx?|xlsx?|pptx?|odt|ods|odp|zip|7z|rar|gz|exe|dmg)$/i.test(p) ? 'other'
  : /\.txt$/i.test(p) ? 'text'
  : 'code'

/** Rows of a comma or tab separated file, with quoted fields. */
export function rows(text, sep) {
  const out = [[]]
  let cell = ''
  let quoted = false
  for (let i = 0; i < text.length && out.length < 400; i++) {
    const c = text[i]
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') cell += text[++i]
      else if (c === '"') quoted = false
      else cell += c
    } else if (c === '"') quoted = true
    else if (c === sep) out.at(-1).push(cell) && (cell = '')
    else if (c === '\n') {
      out.at(-1).push(cell.replace(/\r$/, ''))
      out.push([])
      cell = ''
    } else cell += c
  }
  if (cell) out.at(-1).push(cell)
  return out.filter((r) => r.length)
}

export function span(ms) {
  const s = Math.max(0, Math.round(ms / 1000))
  if (s < 60) return tr`${s} {0:second|seconds}`
  const m = Math.floor(s / 60)
  if (m < 60) return m < 10 && s % 60 ? tr`${m} min ${s % 60} s` : tr`${m} {0:minute|minutes}`
  return tr`${Math.floor(m / 60)} h ${m % 60} min`
}
export const count = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(n >= 1e4 ? 0 : 1)}k` : `${n ?? 0}`)
export function ago(t, now) {
  const s = (now - new Date(t)) / 1000
  if (s < 60) return tr`just now`
  if (s < 3600) return tr`${Math.floor(s / 60)} {0:minute|minutes} ago`
  if (s < 86400) return tr`${Math.floor(s / 3600)} {0:hour|hours} ago`
  return s < 86400 * 7 ? tr`${Math.floor(s / 86400)} {0:day|days} ago` : new Date(t).toLocaleDateString(lang.code)
}
export const size = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : n >= 1e6 ? `${Math.round(n / 1e6)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`)
export function clock(t) {
  const d = new Date(t)
  const day = d.toDateString() === new Date().toDateString() ? '' : `${d.getDate()}/${d.getMonth() + 1} `
  return `${day}${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

export function parseDiff(text) {
  const files = []
  let f, h
  let a = 0
  let b = 0
  for (const l of (text ?? '').split('\n')) {
    if (l.startsWith('diff --git ')) {
      const m = l.match(/^diff --git a\/(.*) b\/(.*)$/)
      f = { path: m?.[2] ?? l, status: 'M', add: 0, del: 0, hunks: [], binary: false }
      h = null
      files.push(f)
    } else if (!f) continue
    else if (l.startsWith('@@')) {
      const m = l.match(/^@@+ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@+(.*)$/)
      a = +(m?.[1] ?? 0)
      b = +(m?.[2] ?? 0)
      h = { at: m?.[3]?.trim() ?? '', lines: [] }
      f.hunks.push(h)
    } else if (!h) {
      if (l.startsWith('new file')) f.status = 'A'
      else if (l.startsWith('deleted file')) f.status = 'D'
      else if (l.startsWith('rename to ')) f.status = 'R'
      else if (l.startsWith('Binary files')) f.binary = true
    } else if (l[0] === '+') {
      h.lines.push({ t: '+', b: b++, s: l.slice(1) })
      f.add++
    } else if (l[0] === '-') {
      h.lines.push({ t: '-', a: a++, s: l.slice(1) })
      f.del++
    } else if (l[0] === ' ') h.lines.push({ t: ' ', a: a++, b: b++, s: l.slice(1) })
  }
  return files
}

/** Keys as they are written on this computer's keyboard. */
export const keys = (s) => (/Mac/.test(navigator.platform) ? s.replaceAll('Ctrl', '⌘').replaceAll('Alt', '⌥') : s)
