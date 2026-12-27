<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Needs from './Needs.svelte'
  import Said from './Said.svelte'
  import Sure from './Sure.svelte'
  import Tool from './Tool.svelte'
  import { tr } from './lang.svelte.js'
  import { KIND } from './lib.js'
  import Recipe from './Recipe.svelte'
  import { act, get, store } from './store.svelte.js'

  let kit = $state.raw({ items: [], errors: [], signed_in: [], used_by: {} })
  let words = $state('')
  let list = $state.raw([])
  let title = $state(tr`Rolica suggests`)
  let busy = $state('')
  let found = $state.raw(null)
  let taking = $state([])
  let values = $state({})
  let picked = $state('')
  let writing = $state(false)
  let skill = $state({ name: '', about: '', body: '' })
  let read = $state.raw({})
  let reading = $state(false)
  let recipes = $state.raw(null)
  let item = $derived(kit.items.find((i) => `${i.what}:${i.name}` === picked))

  const load = () => get('store.list').then((r) => (kit = r), (e) => store.toast(e.message))
  $effect(() => {
    store.roles
    store.kit
    load()
  })
  let turn = 0
  async function search(w) {
    const me = ++turn
    busy = 'search'
    const r = await act('store.search', { words: w })
    if (me !== turn) return
    busy = ''
    if (!r) return
    list = r.list
    title = w ? (r.list.length ? tr`Found` : tr`Nothing was found. Try another word; English ones often find more.`) : tr`Rolica suggests`
    if (r.errors.length) store.toast(r.errors.join(' '))
  }
  $effect(() => {
    search('')
  })
  /** An address rather than words to look for. */
  const place = (s) => /^(https?:\/\/|npm:|pypi:|git@|[~./]|[A-Za-z]:\\|\{)/.test(s) || /^[\w.-]+\/[\w./@#-]+$/.test(s)
  async function look(source) {
    busy = source
    const f = await act('store.look', { source })
    busy = ''
    if (!f) return
    if (!f.offers.length) {
      list = f.list
      title = tr`What is in ${f.source}`
      return
    }
    found = f
    values = {}
    read = {}
    reading = false
    taking = f.offers.length > 12 ? [] : f.offers.map((o) => `${o.what}:${o.name}`)
    // What is out of the ordinary is worth a look before anybody agrees; what worked before is not.
    if (store.setting('read_guides') !== false && f.offers.length <= 3 && f.offers.some((o) => o.odd && !o.known)) study(true)
  }
  async function study(quiet) {
    const id = found.id
    reading = true
    const r = await (quiet ? get('store.read', { source: id }).catch(() => null) : act('store.read', { source: id }))
    if (found?.id !== id) return
    reading = false
    if (r) read = r.guides
  }
  const asked = (o) => [...o.needs, ...(o.what === 'mcp' && o.runs.every((r) => !/^https?:/.test(r)) ? (read[`${o.what}:${o.name}`]?.keys ?? []).filter((k) => k.new) : [])]
  function go(e) {
    e.preventDefault()
    const w = words.trim()
    if (place(w)) look(w)
    else search(w)
  }
  const pairs = (v) => Object.entries(v).filter(([, x]) => x).map(([k, x]) => `${k}=${x}`)
  async function add() {
    busy = 'add'
    const had = found.offers.some((o) => taking.includes(`${o.what}:${o.name}`) && kit.items.some((i) => i.what === o.what && i.name === o.name))
    const r = await act('store.add', { source: found.id, names: taking, values: pairs(values), replace: had })
    busy = ''
    if (!r) return
    found = null
    await load()
    store.toast(tr`Installed. Rolica now tries whether it works.`, false)
  }
  async function update() {
    busy = 'update'
    const r = await act('store.update', {})
    busy = ''
    if (!r) return
    const bad = r.filter((x) => x.error)
    if (bad.length) store.toast(bad.map((x) => `${x.name}: ${x.error}`).join('; '))
    else store.toast(r.some((x) => x.updated) ? tr`${r.filter((x) => x.updated).map((x) => x.name).join(', ')} was updated.` : tr`Everything is up to date.`, false)
    load()
  }
  async function remember() {
    recipes = await act('store.recipes', {})
  }
  const STAGE = { checking: tr`Being checked…`, key: tr`Needs a key before it can be used`, login: tr`Needs you to sign in`, fix: tr`Does not start yet. A repair waits for your yes`, failed: tr`Does not work` }
  async function write(e) {
    e.preventDefault()
    if (kit.items.some((i) => i.what === 'skill' && i.name === skill.name)) return store.toast(tr`There is already one called “${skill.name}”. Please choose another name.`)
    if (await act('skill.save', skill)) {
      writing = false
      skill = { name: '', about: '', body: '' }
      load()
    }
  }
  const have = (l) => kit.items.some((i) => i.origin?.source && i.origin.source === l.source)
</script>

<div class="page"><div>
  <h1>{tr`Toolbox`}</h1>
  <p>{tr`More equipment for the team: connections to the apps you use, new skills, extensions. Install once, and whoever needs it gets it.`}</p>

  <form class="find" onsubmit={go}>
    <Icon name="search" size={21} />
    <input bind:value={words} placeholder={tr`What should the team be able to do? For example: excel, notion, browser`} aria-label={tr`Search the store`} oninput={() => !words && search('')} />
    <button class="btn main" disabled={!!busy}>{busy ? tr`Searching…` : place(words.trim()) ? tr`Look` : tr`Search`}</button>
  </form>
  <p class="hint">{tr`You can also paste a GitHub address, a web page, a folder on this computer, npm:package, pypi:package or an MCP configuration.`}</p>

  {#if kit.items.length || kit.errors.length}
    <div class="row h"><h2 class="grow">{tr`In the toolbox`}</h2>{#if kit.recipes}<button class="btn small quiet" onclick={remember}><Icon name="list" size={16} />{tr`How it was installed`}</button>{/if}<button class="btn small quiet" onclick={() => (writing = true)}><Icon name="plus" size={16} />{tr`Write a skill`}</button><button class="btn small quiet" disabled={busy === 'update'} onclick={update}><Icon name="refresh" size={16} />{busy === 'update' ? tr`Updating…` : tr`Update all`}</button></div>
    {#each kit.errors as e}<p class="bad"><Icon name="warn" size={18} />{e}</p>{/each}
    <div class="grid">
      {#each kit.items as i (`${i.what}:${i.name}`)}
        <button class="card it" onclick={() => (picked = `${i.what}:${i.name}`)}>
          <span class="ic"><Icon name={KIND[i.what][2]} size={22} /></span>
          <span class="grow"><b class="cut">{i.title || i.name}</b><small class="two">{i.about || KIND[i.what][0]}</small>
            {#if i.proof && STAGE[i.proof.stage]}<small class={i.proof.stage === 'checking' ? 'wait' : i.proof.stage === 'failed' ? 'no' : 'you'}>{STAGE[i.proof.stage]}</small>{:else if i.missing.length}<small class="you">{tr`Needs a key before it can be used`}</small>{:else}<small>{KIND[i.what][0]}{kit.used_by[`${i.what}:${i.name}`] ? tr`, used by ${kit.used_by[`${i.what}:${i.name}`].length} {0:person|people}` : ''}</small>{/if}</span>
        </button>
      {/each}
    </div>
  {/if}

  <div class="row h"><h2 class="grow">{title}</h2>{#if !kit.items.length}<button class="btn small quiet" onclick={() => (writing = true)}><Icon name="plus" size={16} />{tr`Write a skill`}</button>{/if}</div>
  <div class="list card" class:busy={busy === 'search'}>
    {#each list as l (l.source + l.name)}
      <div class="line">
        <span class="ic"><Icon name={KIND[l.what]?.[2] ?? 'box'} size={20} /></span>
        <span class="grow"><b>{l.name}</b><small class="two">{l.about}</small><small class="cut">{KIND[l.what]?.[0] ?? tr`Collection`}{l.from ? ` · ${l.from}` : ''}</small></span>
        {#if have(l)}<span class="ok"><Icon name="check" size={18} />{tr`Installed`}</span>{:else}<button class="btn small" disabled={!!busy} onclick={() => look(l.source)}>{busy === l.source ? tr`Opening…` : tr`Look and install`}</button>{/if}
      </div>
    {:else}<p class="dim pad">{busy ? tr`Searching…` : tr`There is nothing here yet.`}</p>{/each}
  </div>
</div></div>

{#if found}
  <Modal title={tr`Install into the toolbox?`} onclose={() => (found = null)} width="42rem">
    <p class="hint">{found.source.startsWith('{') ? tr`From an MCP configuration` : tr`Source: ${found.source}`}{found.version ? tr`, version ${found.version.slice(0, 12)}` : ''}</p>
    {#each found.offers as o (`${o.what}:${o.name}`)}
      {@const id = `${o.what}:${o.name}`}
      <div class="card offer">
        <label class="row"><input type="checkbox" checked={taking.includes(id)} onchange={() => (taking = taking.includes(id) ? taking.filter((x) => x !== id) : [...taking, id])} /><Icon name={KIND[o.what][2]} size={20} /><b class="grow">{o.name}</b><small>{KIND[o.what][0]}</small></label>
        {#if o.about}<Said text={o.about}>{#snippet show([t])}<p class="soft">{t}</p>{/snippet}</Said>{/if}
        {#if o.holds.length}<p class="small dim">{tr`Contains: ${o.holds.join(', ')}`}</p>{/if}
        {#each o.warns as w}<p class="small warn"><Icon name="warn" size={16} /><span>{w}</span></p>{/each}
        {#if o.known}<div class="known"><p class="small"><Icon name="check" size={16} /><span>{tr`Rolica has installed this before and does it the same way again.`}</span></p><Recipe recipe={o.known} /></div>{/if}
        {#if read[id]}{@const g = read[id]}<div class="guide">
            <b><Icon name="eye" size={17} />{tr`What the instructions say`}</b>
            <p>{g.about}</p>
            {#each g.software as s}<p class="small" class:no={!s.here}><Icon name={s.here ? 'check' : 'warn'} size={15} /><span>{s.name}: {s.why}{s.here ? '' : ` ${tr`This program is not on this computer.`}`}</span></p>{/each}
            {#each g.keys as k}<p class="small"><Icon name="key" size={15} /><span><code>{k.name}</code> {k.about}{#if k.where}{' '}<a href={k.where} target="_blank" rel="noopener noreferrer">{k.where}</a>{/if}</span></p>{/each}
            {#each g.warnings as w}<p class="small warn"><Icon name="warn" size={15} /><span>{w}</span></p>{/each}
            <p class="hint">{tr`An AI read this out of what its authors wrote. It can be wrong, and it did not run anything.`}</p>
          </div>{/if}
        {#if o.runs.length}<details open={o.runs.length < 7}><summary>{tr`It will run or connect to`}</summary>{#each o.runs as r}<code>{r}</code>{/each}</details>{/if}
        {#if taking.includes(id) && asked(o).length}<Needs needs={asked(o)} bind:values /><p class="hint">{tr`Keys stay on this computer and are only given to that tool. You can leave them empty and fill them in later.`}</p>{/if}
      </div>
    {/each}
    <p class="hint"><Icon name="warn" size={15} /> {tr`Only install what comes from places you trust. It runs within Rolica's safety limits but still sees what the team sends to it.`}</p>
    <p class="hint">{tr`Right after installing, Rolica starts it once to see whether it works.`}</p>
    <div class="row wrap"><button class="btn main big" disabled={!taking.length || busy === 'add'} onclick={add}>{busy === 'add' ? tr`Installing…` : tr`Install${taking.length > 1 ? tr` ${taking.length} {0:item|items}` : ''}`}</button>{#if found.offers.length <= 12 && found.offers.some((o) => !read[`${o.what}:${o.name}`])}<button class="btn" disabled={reading} onclick={() => study(false)}><Icon name="eye" size={17} />{reading ? tr`An AI is reading the instructions…` : tr`Let an AI read the instructions`}</button>{/if}<button class="btn quiet" onclick={() => (found = null)}>{tr`Never mind`}</button></div>
  </Modal>
{/if}
{#if recipes}
  <Modal title={tr`How it was installed`} onclose={() => (recipes = null)} width="42rem">
    <p class="soft">{tr`Each time something works after installing, Rolica writes down how. The next installation of the same thing goes by this. Keys are never written here, only their names.`}</p>
    {#each recipes as r (r.id)}
      <div class="card offer"><div class="row"><b class="grow">{r.name}</b><small>{KIND[r.what]?.[0]}</small></div><Recipe recipe={r} open onforget={remember} /></div>
    {:else}<p class="dim">{tr`There is nothing here yet.`}</p>{/each}
  </Modal>
{/if}
{#if item}<Tool {item} used={kit.used_by[picked] ?? []} signed={kit.signed_in} onchange={load} onclose={() => (picked = '')} />{/if}
{#if writing}
  <Modal title={tr`Write a skill`} onclose={() => (writing = false)} width="42rem">
    <p class="soft">{tr`A skill is your own way of doing something, written down once for the whole team. For example: how your company lays out a quotation.`}</p>
    <form class="stack" onsubmit={write}>
      <label class="f">{tr`Short name`}<small>{tr`Small letters without accents, joined by dashes`}</small><input class="field" bind:value={skill.name} pattern="[a-z0-9][a-z0-9-]+" required placeholder="quotation" /></label>
      <label class="f">{tr`When to use it?`}<input class="field" bind:value={skill.about} minlength="20" required placeholder={tr`When drafting a quotation for a customer`} /></label>
      <label class="f">{tr`How to do it`}<textarea class="field" rows="10" bind:value={skill.body} minlength="50" required placeholder={tr`Write each step, as you would for somebody new`}></textarea></label>
      <button class="btn main big">{tr`Put into the toolbox`}</button>
    </form>
  </Modal>
{/if}

<style>
  .find { display: flex; align-items: center; gap: 0.8rem; margin: 1.5rem 0 0.5rem; background: var(--panel); border: 1.5px solid var(--line2); border-radius: 1.1rem; padding: 0.4rem 0.45rem 0.4rem 1.1rem; color: var(--dim); }
  .find:focus-within { border-color: var(--run); }
  .find input { flex: 1; min-width: 0; border: 0; outline: none; background: none; font-size: 1.05rem; color: var(--text); min-height: 2.6rem; }
  .h { margin-top: 2rem; }
  .page .h h2 { margin: 0; }
  @container (max-width: 40rem) { .h { flex-wrap: wrap; } .page .h h2 { flex-basis: 100%; } .line { flex-wrap: wrap; } .line .grow { flex-basis: calc(100% - 4rem); } }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(18rem, 100%), 1fr)); gap: 0.7rem; margin-top: 0.7rem; }
  .it { display: flex; gap: 0.9rem; padding: 0.95rem 1rem; align-items: start; transition: border-color 0.15s; min-width: 0; }
  .it:hover { border-color: var(--line2); }
  .ic { width: 2.6rem; height: 2.6rem; border-radius: 0.8rem; background: var(--raise); color: var(--soft); display: grid; place-items: center; flex: none; }
  b { font-weight: 600; display: block; }
  small { display: block; color: var(--dim); font-size: var(--tiny); line-height: 1.45; }
  .two { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; color: var(--soft); }
  .you { color: var(--you-text); font-weight: 600; }
  small.no, p.no { color: var(--bad); }
  .wait { color: var(--run); }
  .small { display: flex; gap: 0.5rem; align-items: start; }
  .small :global(svg) { flex: none; margin-top: 0.2rem; }
  .warn { color: var(--you-text); }
  .known, .guide { background: var(--raise); border-radius: 0.8rem; padding: 0.8rem 0.95rem; display: grid; gap: 0.5rem; }
  .known :global(svg) { color: var(--ok); }
  .guide b { display: flex; gap: 0.5rem; align-items: center; }
  .list { margin-top: 0.7rem; padding: 0.3rem 1.1rem; transition: opacity 0.2s; }
  .list.busy { opacity: 0.55; }
  .line { display: flex; align-items: center; gap: 1rem; padding: 0.85rem 0; border-top: 1px solid var(--line); }
  .line:first-child { border-top: 0; }
  .ok { display: flex; align-items: center; gap: 0.4rem; color: var(--ok); font-weight: 500; font-size: 0.92rem; }
  .bad { display: flex; gap: 0.6rem; color: var(--bad); margin-top: 0.7rem; }
  .pad { padding: 1rem 0; }
  .offer { padding: 0.9rem 1.1rem; display: grid; gap: 0.6rem; overflow-wrap: anywhere; }
  .offer input[type='checkbox'] { width: 1.2rem; height: 1.2rem; accent-color: var(--run); }
  .offer label.row { cursor: pointer; }
  details code { display: block; font-size: var(--tiny); color: var(--soft); margin-top: 0.3rem; }
  summary { cursor: pointer; font-size: 0.92rem; color: var(--soft); }
  .hint :global(svg) { display: inline-block; vertical-align: -0.15rem; }
</style>
