import { lang } from './lang.svelte.js'

/** Font families besides those that are installed. */
const FONTS = {
  standard: "'Be Vietnam Pro'",
  system: 'system-ui',
  serif: "'Noto Serif', 'Source Serif 4', Georgia, 'Times New Roman', serif",
  mono: "'JetBrains Mono Variable', ui-monospace, monospace",
}

/** How the window looks. Theme and drawing belong to the screen it is on; language, size and font are settings of Rolica. */
/** Pixels of a rem at 100 percent. */
const BASE = 14

class Look {
  theme = $state(localStorage.getItem('theme') ?? 'auto')
  /** How a mission is drawn: map | steps */
  shape = $state(localStorage.getItem('shape') ?? 'map')
  /** The list of conversations: put together by project | date | state | none, in the order of active | created | name. */
  group = $state(localStorage.getItem('group') ?? 'project')
  sort = $state(localStorage.getItem('sort') ?? 'active')
  /** Groups whose conversations are not shown. */
  folded = $state(JSON.parse(localStorage.getItem('folded') ?? '[]'))
  /** How wide the user made each panel, in rem; those left out have their usual size. */
  panes = $state(JSON.parse(localStorage.getItem('panes') ?? '{}'))
  /** Whether only the symbols of the sidebar are shown. */
  slim = $state(localStorage.getItem('slim') === 'true')
  /** Percent. */
  size = $state(100)
  font = $state('standard')

  set(k, v) {
    this[k] = v
    localStorage.setItem(k, Array.isArray(v) ? JSON.stringify(v) : v)
    this.apply()
  }
  /** Pixels of a rem, as the browser came to it. */
  get rem() {
    this.size
    return parseFloat(getComputedStyle(document.documentElement).fontSize)
  }
  pane(name, rem) {
    if (rem == null) delete this.panes[name]
    else this.panes[name] = rem
  }
  keep() {
    localStorage.setItem('panes', JSON.stringify(this.panes))
  }
  /** For `style`: the size of a panel, or what it is without the user. */
  wide = (name, usual) => (this.panes[name] ? `${this.panes[name]}rem` : usual)
  /** Take language, size and font from Rolica. */
  async load() {
    const w = await lang.load()
    if (w) this.show(w.text_size, w.font)
  }
  /** Also before it is saved, to see it while choosing. */
  show(size, font) {
    this.size = size
    this.font = font
    this.apply()
  }
  apply() {
    const r = document.documentElement
    if (this.theme === 'auto') delete r.dataset.theme
    else r.dataset.theme = this.theme
    // In a narrow window no larger than leaves room for some words beside each other.
    r.style.fontSize = `min(${(BASE * this.size) / 100}px, max(${BASE}px, 100vw / 18))`
    r.style.setProperty('--font', family(this.font))
    // Chrome keeps to what fitted with the former text until the window changes, unless it has to look again.
    const app = document.getElementById('app')
    if (app) {
      app.style.containerType = 'normal'
      void app.offsetWidth
      app.style.containerType = ''
    }
  }
}
export const family = (f) => FONTS[f] ?? `'${f.replace(/['\\]/g, '')}'`
export const look = new Look()
