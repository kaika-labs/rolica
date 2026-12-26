<script>
  import { untrack } from 'svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Model from './Model.svelte'
  import { tr } from './lang.svelte.js'
  import { ACCESS, KIND, LEVEL, LEVELS, USUAL, effortName, harness } from './lib.js'
  import { said } from './said.svelte.js'
  import { act, get, store } from './store.svelte.js'

  let { role, onclose } = $props()
  const PARTS = [['Mission', tr`What does this person look after?`, tr`The result they are responsible for, in a sentence or two`], ['Method', tr`How do they work?`, tr`The steps, in order`], ['Quality bar', tr`What does good work look like?`, tr`What must be true when the work is done`], ['Limits', tr`What must they not do?`, tr`Work that is not their part`]]
  const r = untrack(() => role)
  const fresh = !r.name
  /** The description is four known sections; anything else in it is kept with the one before. */
  const cut = (body) => {
    const out = Object.fromEntries(PARTS.map(([k]) => [k, '']))
    let at = ''
    for (const l of (body ?? '').split('\n')) {
      const h = l.match(/^## (.*)$/)?.[1].trim()
      if (h && h in out) at = h
      else if (at) out[at] += `${l}\n`
    }
    for (const k in out) out[k] = out[k].trim()
    return out
  }
  let title = $state(r.title ?? '')
  let description = $state(r.description ?? '')
  let access = $state(r.access ?? 'write')
  let gate = $state(r.gate ?? false)
  let parts = $state(cut(r.body))
  const had = fresh ? '' : PARTS.map(([k]) => `## ${k}\n${cut(r.body)[k] || '-'}`).join('\n\n')
  let turning = $state(false)
  /** Put the English description into the user's language; Rolica turns it back when it is saved. */
  async function turn() {
    turning = true
    const got = await act('text.translate', { texts: PARTS.map(([k]) => parts[k]) })
    if (got) PARTS.forEach(([k], i) => (parts[k] = got.texts[i]))
    turning = false
  }
  let harnesses = $state([...(r.harnesses ?? [])])
  let models = $state({ ...r.models })
  let efforts = $state({ ...r.efforts })
  let effort = $state(r.effort ?? '')
  let difficulty = $state(r.difficulty ?? '')
  let tools = $state((r.tools ?? []).join('\n'))
  let deny = $state((r.deny ?? []).join('\n'))
  let paths = $state((r.paths ?? []).join('\n'))
  let has = $state({ skill: [...(r.skills ?? [])], mcp: [...(r.mcps ?? [])], plugin: [...(r.plugins ?? [])] })
  let kit = $state.raw([])
  let busy = $state(false)
  get('store.list').then((s) => (kit = s.items), () => {})
  let clis = $derived(Object.keys(store.harness))

  const name = () => r.name ?? (title.normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/đ/gi, 'd').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40) || 'role')
  const lines = (s) => s.split('\n').map((x) => x.trim()).filter(Boolean)
  const pairs = (o) => Object.entries(o).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`)
  const flip = (list, x) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x])
  async function save(e) {
    e.preventDefault()
    if (fresh && store.role(name())) return store.toast(tr`There is already somebody called “${store.role(name()).title}”. Please choose another name.`)
    busy = true
    const body = PARTS.map(([k]) => `## ${k}\n${parts[k].trim() || '-'}`).join('\n\n')
    // The role itself is in English, so only what was changed here replaces it.
    const words = { ...(title !== r.title && { title }), ...(description !== r.description && { description }), ...(body !== had && { body }) }
    const ok = await act('role.save', {
      name: name(), ...words, access, gate: gate && access !== 'write', effort, harnesses,
      difficulty, models: pairs(models), efforts: pairs(efforts),
      skills: has.skill, mcps: has.mcp, plugins: has.plugin, tools: lines(tools), deny: lines(deny), paths: lines(paths),
    })
    busy = false
    if (ok) {
      store.toast(fresh ? tr`${title} has joined the team.` : tr`Saved.`, false)
      onclose()
    }
  }
</script>

<Modal title={fresh ? tr`Add somebody to the team` : tr`Edit ${r.title}`} {onclose} width="48rem">
  <form class="stack" onsubmit={save}>
    <label class="f">{tr`What are they called?`}<input class="field" bind:value={title} required placeholder={tr`For example: Lesson planner`} /></label>
    <label class="f">{tr`When should they get work, and when not?`}<small>{tr`The leader chooses by this sentence.`}</small><textarea class="field" rows="2" minlength="40" required bind:value={description}></textarea></label>
    <fieldset>
      <legend>{tr`What may they do?`}</legend>
      <div class="three">{#each Object.entries(ACCESS) as [k, [n, about]]}<label class="card" class:on={access === k}><input type="radio" name="access" value={k} bind:group={access} /><b>{n}</b><small>{about}</small></label>{/each}</div>
      {#if access !== 'write'}<label class="switch"><input type="checkbox" bind:checked={gate} /><span>{tr`Checks the work of others and may send it back`}</span></label>{/if}
    </fieldset>
    {#if !fresh && Object.values(parts).some((p) => said.english(p))}<button type="button" class="btn small left" disabled={turning} onclick={turn}><Icon name="translator" size={16} />{turning ? tr`Translating…` : tr`Read and change it in my language`}</button>{/if}
    {#each PARTS as [k, q, hint]}<label class="f">{q}<textarea class="field" rows={k === 'Method' ? 5 : 3} bind:value={parts[k]} placeholder={hint}></textarea></label>{/each}

    {#if kit.length}
      <fieldset>
        <legend>{tr`Equipped with`}</legend>
        {#each Object.entries(KIND) as [k, [n]]}
          {@const all = kit.filter((i) => i.what === k)}
          {#if all.length}<div class="chips"><span class="dim">{n}</span>{#each all as i (i.name)}<button type="button" class="btn small" class:on={has[k].includes(i.name)} aria-pressed={has[k].includes(i.name)} title={i.about} onclick={() => (has[k] = flip(has[k], i.name))}>{i.title || i.name}</button>{/each}</div>{/if}
        {/each}
      </fieldset>
    {/if}
    <details>
      <summary>{tr`More options`}</summary>
      <div class="stack more">
        <div class="f"><b>{tr`Which AI first?`}</b><small class="hint">{tr`Press them in the order you prefer. With none it is automatic. When one has no turns left, another takes over.`}</small>
          <div class="chips">{#each clis as c}<button type="button" class="btn small" class:on={harnesses.includes(c)} onclick={() => (harnesses = flip(harnesses, c))}>{harnesses.includes(c) ? `${harnesses.indexOf(c) + 1}. ` : ''}{harness(c).name}</button>{/each}</div></div>
        <div class="two">
          <label class="f">{tr`How difficult is their work usually?`}<small>{tr`Counts where the leader does not rate the work itself.`}</small><select class="field" bind:value={difficulty}><option value="">{LEVEL.normal}</option>{#each LEVELS.filter((l) => l !== 'normal' || r.difficulty === l) as l (l)}<option value={l}>{LEVEL[l]}</option>{/each}</select></label>
          <label class="f">{tr`How hard to think, whatever the model`}<small>{tr`Leave it to the difficulty, unless this work always needs the same.`}</small><select class="field" bind:value={effort}><option value="">{tr`By difficulty`}</option>{#each [...(effort && !USUAL.includes(effort) ? [effort] : []), ...USUAL] as e (e)}<option value={e}>{effortName(e)}</option>{/each}</select></label>
        </div>
        {#each clis.filter((c) => store.harness[c].models.length) as c (c)}
          <div class="f"><b>{tr`AI model of ${harness(c).name}`}</b><Model h={store.harness[c]} model={models[c] ?? ''} effort={efforts[c] ?? ''} empty={tr`By difficulty`} usual={models[c] ? '' : tr`By difficulty`} onpick={(x) => ((models[c] = x.model), (efforts[c] = x.effort))} /></div>
        {/each}
        <label class="f">{tr`Only these tools may be used`}<small>{tr`One tool per line, for example shell(git *), edit(docs/*), web, mcp:github/get_*. Empty means all that its rights allow.`}</small><textarea class="field mono" rows="2" bind:value={tools}></textarea></label>
        <label class="f">{tr`Never to be used`}<textarea class="field mono" rows="2" bind:value={deny}></textarea></label>
        <label class="f">{tr`Only these paths may be changed`}<textarea class="field mono" rows="2" bind:value={paths}></textarea></label>
      </div>
    </details>
    <div class="row"><button class="btn main big" disabled={busy}>{fresh ? tr`Add to the team` : tr`Save as a new version`}</button><button type="button" class="btn quiet" onclick={onclose}>{tr`Never mind`}</button></div>
  </form>
</Modal>

<style>
  fieldset { border: 0; padding: 0; margin: 0; display: grid; gap: 0.7rem; min-width: 0; }
  legend { font-weight: 600; font-size: 0.94rem; margin-bottom: 0.4rem; padding: 0; }
  .three { display: grid; grid-template-columns: repeat(3, 1fr); gap: 0.6rem; }
  .three label { padding: 0.8rem 0.9rem; cursor: pointer; display: grid; gap: 0.15rem; align-content: start; }
  .three input { position: absolute; opacity: 0; }
  .three .on { border-color: var(--run); background: var(--run-soft); }
  .three label:focus-within { outline: 3px solid color-mix(in srgb, var(--run) 60%, transparent); }
  b { font-weight: 600; }
  small { color: var(--dim); font-size: var(--tiny); line-height: 1.4; }
  .chips { display: flex; flex-wrap: wrap; gap: 0.4rem; align-items: center; }
  .chips .on { background: var(--run-soft); border-color: var(--run); }
  summary { cursor: pointer; font-weight: 600; }
  .more { padding-top: 0.9rem; }
  .more .f { display: grid; gap: 0.35rem; }
  .two { align-items: end; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0.8rem; }
  @container (max-width: 40rem) { .three, .two { grid-template-columns: 1fr; } }
</style>
