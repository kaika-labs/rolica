/** The page's texts. They are written in English, which is also their key in the catalogs of `lang/`; see `src/lang.rs`. */
class Lang {
  code = $state('en')
  /** All languages there are: [code, its own name]. */
  all = $state.raw([])
  words = $state.raw({})

  /** The language of the settings, or another one to look at first. */
  async load(code = '') {
    const r = await fetch(`/words${code && `?of=${code}`}`)
    if (!r.ok) return
    const w = await r.json()
    this.words = w.words
    this.all = w.all
    this.code = w.code
    document.documentElement.lang = w.code
    return w
  }
}
export const lang = new Lang()

/** Which of a word's forms goes with a number, as in `src/lang.rs`. */
function plural(n, code) {
  if (['vi', 'zh', 'ja', 'ko', 'id'].includes(code)) return 0
  if (['fr', 'pt', 'hi'].includes(code)) return +(n > 1)
  if (code === 'ru') return n % 10 === 1 && n % 100 !== 11 ? 0 : n % 10 >= 2 && n % 10 <= 4 && !(n % 100 >= 12 && n % 100 <= 14) ? 1 : 2
  return +(n !== 1)
}

const keys = new WeakMap()
/** tr`Hello ${name}`; `{0:file|files}` in it is the word that goes with the first value. */
export function tr(parts, ...values) {
  let key = keys.get(parts)
  if (key == null) keys.set(parts, (key = parts.reduce((all, p, i) => `${all}{${i - 1}}${p}`)))
  return (lang.words[key] || key).replace(/\{(\d+)(?::([^}]*))?\}/g, (_, i, forms) => {
    if (forms == null) return values[i] ?? ''
    const all = forms.split('|')
    return all[Math.min(plural(+values[i], lang.code), all.length - 1)]
  })
}
