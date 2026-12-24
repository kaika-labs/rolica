// Fills in what a catalog in `lang/` lacks, with the Antigravity CLI of whoever runs it:
//   node tests/words.mjs [language ...]      (all languages when none is named)
// The keys come from `lang/vi.json`, which `cargo test every_text` keeps complete. Existing translations stay as they are.
import { spawn } from 'node:child_process'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'

const NAMES = { zh: 'Simplified Chinese', es: 'Spanish (neutral, for Latin America and Spain)', hi: 'Hindi', pt: 'Brazilian Portuguese', ru: 'Russian', ja: 'Japanese', fr: 'French', de: 'German', ko: 'Korean', id: 'Indonesian' }
const FORMS = { zh: 1, ja: 1, ko: 1, id: 1, ru: 3 }
const MODEL = process.env.WORDS_MODEL ?? 'gemini-4-hydrogen-low'
const file = (l) => new URL(`../lang/${l}.json`, import.meta.url)
const read = (l) => (existsSync(file(l)) ? JSON.parse(readFileSync(file(l), 'utf8')) : {})
const vi = read('vi')
const keys = Object.keys(vi)

const rules = (l) => `You translate the texts of a computer program from English into ${NAMES[l]}. Answer with one JSON array of strings, the translations in the same order and number, and nothing else. Use no tools.

The program is Rolica: a team of AI agents that works on the user's computer. Its users are ordinary people, many of whom hardly know computers. Write what a native speaker would expect in a friendly, well made program: short, natural, polite, no word-for-word translation, the usual words of ${NAMES[l]} software for buttons and settings.

- mission: a piece of work the user gave to the team. task: one part of it, done by one agent. role: a job in the team with its own skills. leader: the agent that plans and talks with the user. toolbox/store: where skills, connections (MCP servers) and plugins are kept.
- "turns" and "turns left" mean how much use of an AI account is left (its quota), never a turn in a game or a rotation.
- CLI, MCP, Git, token, JSON, product names, commands, options (--x), paths, setting names (max_agents) and text in backquotes stay as they are.
- Keep every placeholder {0}, {1} exactly. {0:file|files} chooses a word by the number {0}: translate it as {0:...} with ${FORMS[l] === 3 ? 'three Russian forms separated by | (for 1, for 2-4, for 5 and more)' : FORMS[l] === 1 ? 'a single form and no |' : 'the forms for one and for many separated by |'}.
- A text may be a part of a sentence, put before or after others: keep spaces, line breaks and punctuation at its start and end, and its small or capital first letter where the language has them.
- Each item is [English, Vietnamese]; the Vietnamese is only there to make the meaning clear.
`
const places = (s) => [...new Set([...s.matchAll(/\{(\d+)[:}]/g)].map((m) => m[1]))].sort().join()
const edge = (s) => `${/^\s/.test(s)}${s.endsWith('\n')}`
const good = (l, k, v) => typeof v === 'string' && v.trim() && places(k) === places(v) && edge(k) === edge(v) && (!k.includes('|') || v.split('|').length - 1 <= (k.split('|').length - 1) * (l === 'ru' ? 2 : 1))

const ask = (prompt) => new Promise((done) => {
  const p = spawn('agy', ['--mode', 'plan', '--model', MODEL, '--print-timeout', '5m', '-p', prompt], { stdio: ['ignore', 'pipe', 'inherit'] })
  let out = ''
  p.stdout.on('data', (d) => (out += d))
  p.on('close', () => {
    try {
      done(JSON.parse(out.slice(out.indexOf('['), out.lastIndexOf(']') + 1)))
    } catch {
      console.error('no usable answer:', out.slice(0, 200))
      done([])
    }
  })
})

async function fill(l) {
  const words = read(l)
  for (const k of Object.keys(words)) if (!(k in vi)) delete words[k]
  for (let round = 0; round < 4; round++) {
    const missing = keys.filter((k) => !(k in words))
    const size = round ? 40 : 110
    const parts = Array.from({ length: Math.ceil(missing.length / size) }, (_, i) => missing.slice(i * size, (i + 1) * size))
    await Promise.all([0, 1, 2].map(async () => {
      for (let part; (part = parts.shift()); ) {
        const got = await ask(`${rules(l)}\n${JSON.stringify(part.map((k) => [k, vi[k]]))}`)
        if (got.length !== part.length) continue
        part.forEach((k, i) => good(l, k, got[i]) && (words[k] = got[i]))
        writeFileSync(file(l), JSON.stringify(Object.fromEntries(keys.filter((k) => k in words).map((k) => [k, words[k]])), null, 1))
      }
    }))
    if (!keys.some((k) => !(k in words))) break
  }
  console.log(l, 'lacks', keys.filter((k) => !(k in words)))
}
for (const l of process.argv.length > 2 ? process.argv.slice(2) : Object.keys(NAMES)) await fill(l)
