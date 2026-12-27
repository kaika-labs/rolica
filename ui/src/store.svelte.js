import { lang, tr } from './lang.svelte.js'
import { missionState, open } from './lib.js'
import { look } from './look.svelte.js'
import { said } from './said.svelte.js'

const KINDS = ['project', 'chat', 'mission', 'task', 'run', 'message', 'question', 'proposal', 'harness', 'note']

class Store {
  // Maps by id, replaced (not mutated) a few times a second, so a burst of events costs one update.
  project = $state.raw({})
  chat = $state.raw({})
  mission = $state.raw({})
  task = $state.raw({})
  run = $state.raw({})
  message = $state.raw({})
  question = $state.raw({})
  proposal = $state.raw({})
  harness = $state.raw({})
  note = $state.raw({})
  roles = $state.raw([])
  meta = $state.raw({})
  ready = $state(false)
  online = $state(false)
  denied = $state('')
  /** Nobody can see the window. */
  hidden = $state(document.hidden)
  now = $state(Date.now())
  /** Text being written right now, per run. */
  live = $state.raw({})
  /** Transcript of the run that is open in the drawer. */
  log = $state.raw({ run: '', entries: [], more: false })

  /** What setup found on this machine, and how far each download is. */
  setup = $state.raw(null)
  /** Whether the setup fills the window. */
  first = $state(false)
  settings = $state.raw([])
  /** What is known about a newer Rolica; see `update.check`. */
  update = $state.raw(null)
  /** While this window waits for Rolica to go away: 'update', 'keep' or 'delete'. */
  leaving = $state('')
  /** Another version runs than the one that this page came with. */
  stale = $state(false)
  /** Which of the two is asked about: 'update' or 'uninstall'. */
  asking = $state('')
  /** Counts how often something in the toolbox was checked or changed. */
  kit = $state(0)

  /** Who would work on each task and with which model, as things stand; see `askWho`. */
  who = $state.raw({})
  view = $state({ page: 'home', chat: '', mission: '', task: '', review: '', revise: '' })
  toasts = $state([])
  /** The project the next new conversation belongs to. */
  where = $state('desk')
  /** Counts how often somebody asked for the field to write in. */
  asked = $state(0)
  /** What was written but not sent, per conversation. */
  drafts = $state(JSON.parse(localStorage.getItem('drafts') ?? '{}'))
  /** Files that go with it, some still on their way. */
  bags = $state({})
  /** The conversation that is being fetched. */
  fetching = $state('')
  /** Conversations deleted while this window is open. */
  gone = $state.raw({})

  #queue = []
  #scheduled = false
  #syncing = false
  #again = false
  #skew = 0
  /** What belongs to conversations that were opened; a snapshot only holds the latest of all. */
  #past = { chat: {}, message: {}, mission: {}, task: {}, run: {}, note: {} }
  #opened = new Set()
  #ws = null

  constructor() {
    setInterval(() => {
      if (!document.hidden) this.now = Date.now() + this.#skew
    }, 1000)
    document.addEventListener('visibilitychange', () => ((this.hidden = document.hidden), this.#seen()))
    // Fields that do not keep by themselves what is typed. The one for messages does.
    document.addEventListener('focusin', ({ target: n }) => n.matches?.('textarea, input:not([type=checkbox], [type=range])') && !n.closest('[data-kept]') && !this.#edited.has(n) && this.#edited.set(n, n.value))
    addEventListener('pagehide', () => this.#keep())
    this.connect()
  }
  /** While somebody looks, quotas are read more often. */
  #seen() {
    if (this.#ws?.readyState === 1) this.#ws.send(document.hidden ? 'hidden' : 'visible')
  }

  async load() {
    const r = await fetch('/api/state')
    if (r.status === 401) {
      this.denied = (await r.json()).error
      return false
    }
    const s = await r.json()
    // After an update the page has to be the one that belongs to it.
    if (this.meta.version && this.meta.version !== s.version) {
      s.version = this.meta.version
      this.stale = true
      this.#renew()
    } else if (this.meta.version && !this.online) this.leaving = ''
    if (!lang.all.length) await look.load().catch(() => {})
    this.#skew = new Date(s.now) - Date.now()
    for (const k of KINDS) this[k] = { ...this.#past[k], ...byId(s[k]) }
    // Roles are written in English; people see them in their own language.
    this.roles = s.roles.map((r) => ({ ...r, ...r.shown }))
    this.meta = s
    this.live = {}
    if (!this.project[this.where] || this.project[this.where].archived) this.where = 'desk'
    // Anything may have happened to the others while nobody told this window.
    this.#opened.clear()
    if (this.view.chat) this.#fetch(this.view.chat)
    // Only somebody new is sent to the setup, so only they wait for what it finds.
    const looking = this.look()
    if (!Object.values(this.harness).some((h) => h.status === 'ok')) await looking
    get('settings.show').then((r) => {
        this.settings = r.settings
        const on = this.setting('allow_unsandboxed')
        this.meta = { ...this.meta, blocked: !this.meta.sandboxed && !on }
      }, () => {})
    if (!this.ready) this.#resume()
    this.ready = true
    this.news()
    return true
  }

  /** How things stand with updates. With `ask`, on the Internet. */
  async news(ask = false) {
    const u = await get('update.check', { known: !ask }).catch((e) => ({ ...this.update, error: e.message }))
    this.update = u
    // How the last one ended is told once, by the first window that hears of it.
    if (u.last?.at && u.last.at !== localStorage.getItem('changed')) {
      localStorage.setItem('changed', u.last.at)
      if (Date.now() - new Date(u.last.at) < 24 * 3600e3) this.toast(u.last.ok ? tr`Rolica ${u.last.to} is ready.` : u.last.error, !u.last.ok)
    }
    return u
  }
  #edited = new Map()
  /** Whether something is typed or open that would be lost with this page. Messages are kept as drafts. */
  get unsaved() {
    for (const [n, was] of this.#edited) if (!n.isConnected || n.value === was) this.#edited.delete(n)
    return this.#edited.size > 0 || !!document.querySelector('dialog[open]') || Object.values(this.bags).some((b) => b.length)
  }
  /** Load the new page as soon as nothing is lost by it. Until then a line offers it. */
  #renew() {
    if (this.asking === 'update') this.asking = ''
    if (this.unsaved) setTimeout(() => this.#renew(), 1000)
    else this.reload()
  }
  reload() {
    this.#keep()
    sessionStorage.setItem('view', JSON.stringify({ ...this.view, where: this.where }))
    location.reload()
  }
  /** Back to where the page from before the update was. */
  #resume() {
    const was = JSON.parse(sessionStorage.getItem('view') ?? 'null')
    sessionStorage.removeItem('view')
    if (!was) return
    this.where = this.project[was.where] ? was.where : 'desk'
    if (was.page === 'work' && this.chat[was.chat]) this.openChat(was.chat, was.mission)
    else if (was.page !== 'work') this.go(was.page)
    this.asked++ // the cursor goes back to where one writes
  }

  async #settings() {
    this.settings = (await get('settings.show')).settings
    const had = lang.code
    await look.load()
    if (had === lang.code) return
    said.forget()
    await this.#sync()
  }

  async look() {
    this.setup = await get('setup.status').catch(() => this.setup)
  }
  /** What keeps the team from having any AI at all: nothing, a missing assistant, a missing sign-in, or that the user switched it off. */
  get lacks() {
    const all = Object.values(this.harness).filter((h) => h.installed && h.status !== 'disabled')
    if (all.some((h) => ['ok', 'limited', 'checking'].includes(h.status))) return ''
    if (all.some((h) => h.status === 'login')) return 'login'
    return Object.values(this.harness).some((h) => h.status === 'disabled') && !all.length ? 'off' : 'cli'
  }
  /** Where the user can do something about what is lacking. */
  supply() {
    this.lacks === 'off' ? this.go('accounts') : this.welcome()
  }
  welcome() {
    this.first = true
    this.look()
  }
  setting(k) {
    return this.settings.find((s) => s.key === k)?.value
  }

  /** Take a fresh snapshot. Events that arrive meanwhile wait in the queue and are applied on top. */
  async #sync() {
    this.#queue = [] // older than the snapshot to come, and some may be missing between them
    this.#again = true
    if (this.#syncing) return true
    this.#syncing = true
    let ok = true
    while (ok && this.#again) {
      this.#again = false
      ok = await this.load().catch(() => false)
    }
    this.#syncing = false
    this.#flush()
    const run = this.log.run
    if (ok && run) {
      this.log = { run: '', entries: [], more: false }
      this.openLog(run).catch(() => {})
    }
    return ok
  }

  async connect() {
    const ws = (this.#ws = new WebSocket(`ws://${location.host}/ws`))
    ws.onopen = async () => {
      this.#seen()
      this.online = await this.#sync()
      if (!this.online) ws.close() // and try again from the start
    }
    ws.onmessage = (e) => {
      const m = JSON.parse(e.data)
      if (m.type === 'resync' || m.type === 'roles') return this.#sync().then((ok) => ok || ws.close())
      if (m.type === 'update') return this.news()
      if (m.type === 'settings') return this.#settings().catch(() => {})
      if (m.type === 'setup' && m.name === 'app' && this.update) {
        this.update = { ...this.update, progress: m.progress }
        // From here on it is up to the new one; this window only waits.
        if (m.progress.stage === 'install') this.leaving = 'update'
        if (['done', 'failed'].includes(m.progress.stage)) this.leaving = ''
      }
      if (m.type === 'setup') {
        if (this.setup) this.setup = { ...this.setup, pieces: this.setup.pieces.map((p) => (p.name === m.name ? { ...p, progress: m.progress } : p)) }
        if (m.name === 'app' && !this.first) {
          if (m.progress.stage === 'failed') this.toast(m.progress.error)
          else if (m.progress.stage === 'done' && m.progress.same) this.toast(tr`Rolica ${this.meta.version} is the newest version.`, false)
          return
        }
        if (['done', 'failed'].includes(m.progress.stage)) this.look().then(() => {
          const p = this.setup?.pieces.find((p) => p.name === m.name)
          if (this.first || !p) return
          if (m.progress.stage === 'failed') this.toast(`${p.title}: ${m.progress.error}`)
          else this.toast(m.progress.same ? tr`${p.title} is already the newest version.` : tr`${p.title} is ready.`, false)
        })
        return
      }
      this.#queue.push(m)
      this.#schedule()
    }
    ws.onclose = async () => {
      this.online = false
      if (!this.ready && !this.denied) await this.load().catch(() => {})
      if (!this.denied) setTimeout(() => this.connect(), 1200)
    }
  }

  #schedule() {
    if (this.#scheduled) return
    this.#scheduled = true
    const go = () => {
      this.#scheduled = false
      this.#flush()
    }
    // Often enough to read along, rarely enough to leave the frames to the animation.
    setTimeout(go, document.hidden ? 500 : 60)
  }

  #flush() {
    const q = this.#queue
    if (!q.length || this.#syncing) return
    this.#queue = []
    const changed = {}
    const edit = (k) => (changed[k] ??= { ...this[k] })
    let entries
    for (const m of q) {
      if (m.kind === 'proof') this.kit++
      if (m.type === 'entity') {
        if (!KINDS.includes(m.kind)) continue
        const old = this[m.kind][m.data.id ?? m.data.name]
        edit(m.kind)[m.data.id ?? m.data.name] = m.data
        if (m.kind === 'run' && m.data.ended && this.live[m.data.id]) delete edit('live')[m.data.id]
        if (m.kind === 'harness' && old?.status !== m.data.status) this.look()
        this.#notice(m.kind, old, m.data)
      } else if (m.type === 'deleted') {
        if (KINDS.includes(m.kind)) delete edit(m.kind)[m.id]
        if (m.kind === 'chat') {
          this.gone = { ...this.gone, [m.id]: true }
          for (const k of ['message', 'mission', 'question', 'proposal', 'run']) for (const e of Object.values(this[k])) if (e.chat === m.id) delete edit(k)[e.id]
          for (const k in this.#past) for (const e of Object.values(this.#past[k])) if (e.id === m.id || e.chat === m.id) delete this.#past[k][e.id]
          if (this.view.chat === m.id) this.#leave()
        }
      } else if (m.type === 'delta') {
        const l = edit('live')
        l[m.run] = ((l[m.run] ?? '') + m.text).slice(-6000)
      } else if (m.type === 'log') {
        if (m.entry.kind === 'text') delete edit('live')[m.entry.run]
        if (m.entry.run === this.log.run && m.entry.seq > (this.log.entries.at(-1)?.seq ?? 0)) (entries ??= []).push(m.entry)
      }
    }
    for (const k in changed) this[k] = changed[k]
    if (entries) {
      const all = [...this.log.entries, ...entries]
      const cut = all.length > 4000
      this.log = { ...this.log, entries: cut ? all.slice(-3000) : all, more: cut || this.log.more }
    }
  }

  #notice(kind, old, e) {
    if (kind === 'mission') {
      if (!old && e.chat === this.view.chat && this.view.page === 'work' && !this.view.review) this.view.mission = e.id
      if (old && old.status !== e.status && ['awaiting_approval', 'in_review'].includes(e.status)) this.#ring(missionState(e).text, e.title, e)
      if (!old && e.status === 'awaiting_approval') this.#ring(tr`A new plan waits for approval`, e.title, e)
    }
    if (kind === 'question' && !old) this.#ring(tr`The leader asks you`, e.question, e)
  }
  #ring(title, body, of) {
    if (document.hidden && window.Notification?.permission === 'granted') {
      const n = new Notification(title, { body, icon: '/icon.svg' })
      n.onclick = () => (window.focus(), this.openChat(of.chat))
    }
  }

  /** The desk first: the place for work that belongs to no project. */
  get projects() {
    return Object.values(this.project).filter((p) => !p.archived).sort((a, b) => (b.kind === 'desk') - (a.kind === 'desk') || !!b.pinned - !!a.pinned)
  }
  /** Conversations at hand, those of hidden projects left out. */
  chats(project, by = look.sort) {
    const order = by === 'name' ? (a, b) => a.title.localeCompare(b.title, lang.code) : (a, b) => (a[by] < b[by] ? 1 : -1)
    return Object.values(this.chat).filter((c) => !c.archived && (!project || c.project === project) && !this.project[c.project]?.archived).sort(order)
  }
  /** For each conversation what stands out about it; worked out once for all of them. */
  #states = $derived.by(() => {
    const s = {}
    for (const m of Object.values(this.mission)) if (open(m) && !m.paused && !missionState(m).yours) s[m.chat] = 'working'
    for (const r of Object.values(this.run)) if (!r.task && r.status === 'running') s[r.chat] = 'working'
    for (const y of this.yours()) s[y.chat] = 'yours'
    return s
  })
  chatState(c) {
    return this.#states[c.id] ?? (c.unread ? 'unread' : 'idle')
  }
  missions(project, chat) {
    return Object.values(this.mission).filter((m) => (!project || m.project === project) && (!chat || m.chat === chat)).sort((a, b) => (a.created < b.created ? 1 : -1))
  }
  tasks(mission) {
    return Object.values(this.task).filter((t) => t.mission === mission)
  }
  runs(task) {
    return Object.values(this.run).filter((r) => r.task === task)
  }
  leaderRun(chat) {
    return Object.values(this.run).findLast((r) => r.chat === chat && !r.task && r.status === 'running')
  }
  #asked = {}
  /** Fetch who would work on the tasks of a mission, and again when something that decides it has changed. */
  askWho(mission) {
    const mark = JSON.stringify([
      this.mission[mission]?.plan_version,
      this.tasks(mission).map((t) => [t.id, t.role, t.status, t.cli, t.model, t.effort, t.ultracode, t.difficulty]),
      Object.values(this.harness).map((h) => [h.name, h.status, h.on_request, h.picks, h.models.length]),
      this.roles.map((r) => [r.name, r.version]),
    ])
    if (this.#asked[mission] === mark) return
    this.#asked[mission] = mark
    get('mission.show', { id: mission }).then((r) => this.#asked[mission] === mark && (this.who = { ...this.who, ...r.who }), () => delete this.#asked[mission])
  }
  role(name) {
    return this.roles.find((r) => r.name === name)
  }
  /** Things only the user can move forward. */
  yours() {
    return [
      ...Object.values(this.question).filter((q) => q.answer == null).map((q) => ({ id: q.id, kind: 'question', chat: q.chat, project: q.project, text: q.question, at: q.at })),
      ...Object.values(this.mission)
        .filter((m) => m.status === 'awaiting_approval' || (m.status === 'in_review' && !m.changes_requested))
        .map((m) => ({ id: m.id, kind: m.status, chat: m.chat, project: m.project, mission: m, text: m.title, at: m.updated })),
      ...Object.values(this.proposal).filter((p) => p.status === 'open').map((p) => ({ id: p.id, kind: 'proposal', chat: p.chat, project: p.project, text: p.title, at: p.at })),
    ].filter((y) => !this.project[y.project]?.archived)
  }

  go(page) {
    this.view.page = page
    this.view.task = ''
  }
  #saving = 0
  draft(id, text) {
    this.drafts[id] = text
    clearTimeout(this.#saving)
    this.#saving = setTimeout(() => this.#keep(), 300)
  }
  #keep() {
    clearTimeout(this.#saving)
    localStorage.setItem('drafts', JSON.stringify(Object.fromEntries(Object.entries(this.drafts).filter(([, t]) => t))))
  }
  /** Bring a file to Rolica; it goes along with the next message of `id`. */
  bring(id, file) {
    // Read back, because only what is read from the state is watched.
    this.bags[id] ??= []
    const all = this.bags[id]
    const look = /^image\/(png|jpeg|gif|webp|avif)$/.test(file.type) ? URL.createObjectURL(file) : ''
    all.push({ id: Math.random(), name: file.name, size: file.size, part: 0, path: '', error: '', look })
    const mine = all.at(-1)
    const x = new XMLHttpRequest()
    x.upload.onprogress = (e) => e.lengthComputable && (mine.part = e.loaded / e.total)
    x.onload = () => {
      let r = {}
      try {
        r = JSON.parse(x.responseText)
      } catch {}
      if (x.status === 200) mine.path = r.path
      else mine.error = r.error ?? tr`This file could not be copied`
    }
    // A folder ends up here as well: the browser cannot read it as one file.
    x.onerror = () => (mine.error = tr`This file could not be copied`)
    x.open('POST', `/api/attach?name=${encodeURIComponent(file.name)}`)
    x.send(file)
    mine.stop = () => x.abort()
  }
  unbring(id, f) {
    f.stop?.()
    if (f.look) URL.revokeObjectURL(f.look)
    this.bags[id] = this.bags[id].filter((x) => x.id !== f.id)
  }
  /** To the conversation above or below in the sidebar. */
  step(n) {
    const rows = [...document.querySelectorAll('.rail [data-chat]')].map((r) => r.dataset.chat)
    const all = rows.length ? rows : this.chats('', 'active').map((c) => c.id)
    if (!all.length) return
    const at = all.indexOf(this.view.page === 'work' ? this.view.chat : '')
    this.openChat(all[at < 0 ? (n > 0 ? 0 : all.length - 1) : (at + n + all.length) % all.length])
  }
  /** To the field where a new conversation begins. */
  begin(project) {
    this.where = project ?? 'desk'
    this.go('home')
    this.asked++
  }
  search() {
    this.go('talks')
    this.asked++
  }
  /** `chat` is given for one that this window may not know yet. */
  openChat(id, mission, chat) {
    if (chat && !this.chat[id]) this.chat = { ...this.chat, [id]: chat }
    this.view.page = 'work'
    this.view.task = ''
    this.view.chat = id
    this.view.mission = mission ?? this.missions('', id).find(open)?.id ?? ''
    this.#fetch(id)
  }
  openMission(id) {
    const m = this.mission[id]
    if (m) this.openChat(m.chat, id)
  }
  #leave() {
    this.view.chat = this.view.mission = this.view.task = this.view.review = ''
    if (this.view.page === 'work') this.view.page = 'home'
  }
  /** All of a conversation, once; from then on its news arrive by themselves. */
  async #fetch(id) {
    if (this.#opened.has(id)) return
    this.#opened.add(id)
    this.fetching = id
    try {
      const r = await get('chat.show', { chat: id })
      r.chat = [r.chat]
      for (const k in this.#past) {
        const page = byId(r[k])
        Object.assign(this.#past[k], page)
        // What this window has is newer than the answer, and messages stand in the order they were written.
        const all = { ...page, ...this[k] }
        this[k] = k === 'message' ? byId(Object.values(all).sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : 0))) : all
      }
      if (this.view.chat === id && !this.view.mission) this.view.mission = this.missions('', id).find(open)?.id ?? ''
    } catch (e) {
      this.#opened.delete(id)
      if (this.view.chat !== id) return
      this.toast(e.message)
      this.#leave()
    } finally {
      if (this.fetching === id) this.fetching = ''
    }
  }

  async openLog(run) {
    if (this.log.run === run) return
    this.log = { run, entries: [], more: false }
    if (!run) return
    const { entries } = await get('run.log', { id: run })
    if (this.log.run !== run) return
    const seen = new Set(entries.map((e) => e.seq))
    this.log = { run, entries: [...entries, ...this.log.entries.filter((e) => !seen.has(e.seq))], more: entries.length >= 300 }
  }
  async olderLog() {
    const { run, entries } = this.log
    const r = await get('run.log', { id: run, before: entries[0]?.seq ?? 0 })
    const first = this.log.entries[0]?.seq ?? Infinity
    if (this.log.run === run) this.log = { run, entries: [...r.entries.filter((e) => e.seq < first), ...this.log.entries], more: r.entries.length >= 300 }
  }

  toast(text, bad = true) {
    const t = { id: Math.random(), text, bad }
    this.toasts.push(t)
    setTimeout(() => (this.toasts = this.toasts.filter((x) => x.id !== t.id)), bad ? 9000 : 4000)
  }
}

const byId = (list) => Object.fromEntries((list ?? []).map((e) => [e.id ?? e.name, e]))

/** Do one of Rolica's actions; `rolica <noun> <verb>` in a terminal does the same. */
export async function get(action, args = {}) {
  const r = await fetch(`/api/do/${action}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(args) })
  const v = await r.json().catch(() => ({ error: tr`Rolica does not answer` }))
  if (!r.ok) throw new Error(v.error)
  return v
}
/** The same, with its error shown to the user. Resolves to false when it failed. */
const going = new Set()
const looked = {}
/** Somebody is about to choose a model, so its maker is asked in the background what there is now. */
export function askAgain(name) {
  if (Date.now() - (looked[name] ?? 0) < 60e3) return
  looked[name] = Date.now()
  get('cli.look', { name }).catch(() => delete looked[name])
}

export async function act(action, args) {
  // A second press while the first is still at work means the same thing.
  const key = `${action} ${JSON.stringify(args ?? {})}`
  if (going.has(key)) return false
  going.add(key)
  try {
    return (await get(action, args)) ?? true
  } catch (e) {
    store.toast(e.message)
    return false
  } finally {
    going.delete(key)
  }
}

export const store = new Store()
