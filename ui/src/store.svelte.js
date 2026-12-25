import { lang, tr } from './lang.svelte.js'
import { missionState, open } from './lib.js'
import { look } from './look.svelte.js'
import { said } from './said.svelte.js'

const KINDS = ['project', 'mission', 'task', 'run', 'message', 'question', 'proposal', 'harness', 'note']

class Store {
  // Maps by id, replaced (not mutated) a few times a second, so a burst of events costs one update.
  project = $state.raw({})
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
  /** Per project: where the next page of older missions starts, or null when all are here. */
  older = $state.raw({})
  ready = $state(false)
  online = $state(false)
  denied = $state('')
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

  view = $state({ page: 'home', project: 'desk', mission: '', task: '', review: '', revise: '' })
  toasts = $state([])

  #queue = []
  #scheduled = false
  #syncing = false
  #again = false
  #skew = 0
  /** Older pages the user asked for; a new snapshot does not hold them. */
  #past = { mission: {}, task: {}, run: {}, note: {} }
  #ws = null

  constructor() {
    setInterval(() => {
      if (!document.hidden) this.now = Date.now() + this.#skew
    }, 1000)
    document.addEventListener('visibilitychange', () => this.#seen())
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
    if (!lang.all.length) await look.load().catch(() => {})
    this.#skew = new Date(s.now) - Date.now()
    for (const k of KINDS) this[k] = { ...this.#past[k], ...byId(s[k]) }
    this.older = s.older
    // Roles are written in English; people see them in their own language.
    this.roles = s.roles.map((r) => ({ ...r, ...r.shown }))
    this.meta = s
    this.live = {}
    if (!this.project[this.view.project] || this.project[this.view.project].archived) {
      this.view.project = 'desk'
      this.view.mission = ''
    }
    // Only somebody new is sent to the setup, so only they wait for what it finds.
    const looking = this.look()
    if (!Object.values(this.harness).some((h) => h.status === 'ok')) await looking
    get('settings.show').then((r) => {
        this.settings = r.settings
        const on = this.setting('allow_unsandboxed')
        this.meta = { ...this.meta, blocked: !this.meta.sandboxed && !on }
      }, () => {})
    this.ready = true
    return true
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
  /** What keeps the team from having any AI at all: nothing, a missing assistant or a missing sign-in. */
  get lacks() {
    const all = Object.values(this.harness).filter((h) => h.installed && h.status !== 'disabled')
    if (all.some((h) => ['ok', 'limited', 'checking'].includes(h.status))) return ''
    return all.some((h) => h.status === 'login') ? 'login' : 'cli'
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
      if (m.type === 'settings') return this.#settings().catch(() => {})
      if (m.type === 'setup') {
        if (this.setup) this.setup = { ...this.setup, pieces: this.setup.pieces.map((p) => (p.name === m.name ? { ...p, progress: m.progress } : p)) }
        if (['done', 'failed'].includes(m.progress.stage)) this.look()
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
      if (m.type === 'entity') {
        if (!KINDS.includes(m.kind)) continue
        const old = this[m.kind][m.data.id ?? m.data.name]
        edit(m.kind)[m.data.id ?? m.data.name] = m.data
        if (m.kind === 'run' && m.data.ended && this.live[m.data.id]) delete edit('live')[m.data.id]
        if (m.kind === 'harness' && old?.status !== m.data.status) this.look()
        this.#notice(m.kind, old, m.data)
      } else if (m.type === 'deleted') {
        if (KINDS.includes(m.kind)) delete edit(m.kind)[m.id]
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
      if (!old && e.project === this.view.project && this.view.page === 'work' && !this.view.review) this.view.mission = e.id
      if (old && old.status !== e.status && ['awaiting_approval', 'in_review'].includes(e.status)) this.#ring(missionState(e).text, e.title)
      if (!old && e.status === 'awaiting_approval') this.#ring(tr`A new plan waits for approval`, e.title)
    }
    if (kind === 'question' && !old) this.#ring(tr`The leader asks you`, e.question)
  }
  #ring(title, body) {
    if (document.hidden && window.Notification?.permission === 'granted') {
      const n = new Notification(title, { body, icon: '/icon.svg' })
      n.onclick = () => window.focus()
    }
  }

  /** The desk first: the place for work that belongs to no project. */
  get projects() {
    return Object.values(this.project).filter((p) => !p.archived).sort((a, b) => (b.kind === 'desk') - (a.kind === 'desk'))
  }
  missions(project) {
    return Object.values(this.mission).filter((m) => !project || m.project === project).sort((a, b) => (a.created < b.created ? 1 : -1))
  }
  tasks(mission) {
    return Object.values(this.task).filter((t) => t.mission === mission)
  }
  runs(task) {
    return Object.values(this.run).filter((r) => r.task === task)
  }
  leaderRun(project) {
    return Object.values(this.run).findLast((r) => r.project === project && !r.task && r.status === 'running')
  }
  role(name) {
    return this.roles.find((r) => r.name === name)
  }
  /** Things only the user can move forward. */
  yours(project) {
    const mine = (e) => !project || e.project === project
    return [
      ...Object.values(this.question).filter((q) => mine(q) && q.answer == null).map((q) => ({ id: q.id, kind: 'question', project: q.project, text: q.question, at: q.at })),
      ...Object.values(this.mission)
        .filter((m) => mine(m) && (m.status === 'awaiting_approval' || (m.status === 'in_review' && !m.changes_requested)))
        .map((m) => ({ id: m.id, kind: m.status, project: m.project, mission: m, text: m.title, at: m.updated })),
      ...Object.values(this.proposal).filter((p) => mine(p) && p.status === 'open').map((p) => ({ id: p.id, kind: 'proposal', project: p.project, text: p.title, at: p.at })),
    ].filter((y) => !this.project[y.project]?.archived)
  }

  go(page) {
    this.view.page = page
    this.view.task = ''
  }
  openProject(id, mission) {
    this.view.page = 'work'
    this.view.task = ''
    this.view.project = id
    this.view.mission = mission ?? this.missions(id).find(open)?.id ?? ''
  }
  openMission(id) {
    const m = this.mission[id]
    if (m) this.openProject(m.project, id)
  }

  /** Fetch missions until some appear that are not in the list yet. */
  async olderMissions(project) {
    let fresh = false
    while (!fresh && this.older[project]) {
      const r = await get('mission.older', { project, before: this.older[project] })
      fresh = r.mission.some((m) => !this.mission[m.id])
      for (const k in this.#past) {
        const page = byId(r[k])
        this.#past[k] = { ...page, ...this.#past[k] }
        this[k] = { ...page, ...this[k] }
      }
      this.older = { ...this.older, [project]: r.older }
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
export async function act(action, args) {
  try {
    return (await get(action, args)) ?? true
  } catch (e) {
    store.toast(e.message)
    return false
  }
}

export const store = new Store()
