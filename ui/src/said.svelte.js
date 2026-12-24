/** The team works in English. This shows what it wrote in the user's language; Rolica translates each text once and keeps it. */
import { lang } from './lang.svelte.js'
import { get, store } from './store.svelte.js'

const COMMON = /\b(the|and|of|with|is|are|for|this|that|was|were|not|from|to)\b/i

class Said {
  known = $state.raw({})
  busy = $state.raw({})
  #want = new Set()
  #timer = 0

  /** Whether there is something to translate. */
  english(t) {
    if (lang.code === 'en' || !t || !COMMON.test(t)) return false
    const letters = t.match(/\p{L}/gu) ?? []
    return letters.filter((c) => c > '\x7f').length < letters.length * 0.04
  }
  /** Texts that are asked for at the same time go together. */
  ask(texts) {
    const all = texts.filter((t) => this.english(t) && !(t in this.known) && !this.busy[t])
    if (!all.length) return
    all.forEach((t) => this.#want.add(t))
    this.busy = { ...this.busy, ...Object.fromEntries(all.map((t) => [t, true])) }
    clearTimeout(this.#timer)
    this.#timer = setTimeout(() => this.#send(), 40)
  }
  async #send() {
    const [texts, to] = [[...this.#want], lang.code]
    this.#want.clear()
    const got = await get('text.translate', { texts, to }).then((r) => r.texts, (e) => (store.toast(e.message), texts))
    if (to !== lang.code) return
    this.known = { ...this.known, ...Object.fromEntries(texts.map((t, i) => [t, got[i]])) }
    this.busy = Object.fromEntries(Object.entries(this.busy).filter(([t]) => !texts.includes(t)))
  }
  /** After a failure or a change of language. */
  forget(texts) {
    this.known = texts ? Object.fromEntries(Object.entries(this.known).filter(([t]) => !texts.includes(t))) : {}
    if (!texts) this.busy = {}
  }
}
export const said = new Said()
