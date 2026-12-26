<script>
  import { tr } from './lang.svelte.js'
  import { effortName, group, pays, standing, title, USUAL } from './lib.js'
  import { askAgain } from './store.svelte.js'

  /** Choose a model of one assistant, then its version, then how hard it thinks. `onpick` gets all of it at once. */
  let { h, model = '', effort = '', ultracode = false, empty = tr`The maker's own choice`, usual = '', swarm = false, onpick } = $props()
  $effect(() => askAgain(h.name))
  const TYPED = '*'
  let typing = $state(false)
  let groups = $derived(group(h, model))
  let mine = $derived(groups.find((g) => g.all.some((o) => o.id === model)))
  let offer = $derived(mine?.all.find((o) => o.id === model))
  /** What is worked with when nobody chooses, where the maker tells. */
  let first = $derived(model ? null : h.models.find((o) => o.first))
  let stand = $derived(standing(h, model))
  let levels = $derived.by(() => {
    const o = offer ?? first
    const all = o && !o.open ? o.efforts : USUAL
    return effort && !all.includes(effort) ? [...all, effort] : all
  })
  const pick = (o, more = {}) => {
    const has = !o || o.open || o.efforts.includes(effort)
    onpick({ model: o?.id ?? '', effort: has ? effort : '', ultracode: ultracode && (!o || may(o)), ...more })
  }
  const may = (o) => o.open || o.efforts.includes('xhigh')
  function line(v) {
    typing = v === TYPED
    if (!typing) pick(groups.find((g) => g.key === v)?.all[0])
  }
  function type(e) {
    const id = e.target.value.trim()
    if (id) (typing = false), pick({ id, open: true, efforts: [] })
  }
  const version = (o) => (o.latest ? tr`Always the newest (${o.version})` : o.label)
</script>

<div class="model" onfocusin={() => askAgain(h.name)}>
  <label>{tr`AI model`}<select class="field" value={typing || (model && !mine) ? TYPED : (mine?.key ?? '')} onchange={(e) => line(e.target.value)}>
    <option value="">{empty}</option>
    {#each groups.filter((g) => !g.old) as g (g.key)}<option value={g.key}>{g.name}{new Set(g.all.map((o) => o.pays)).size === 1 && pays(g.all[0]) ? ` · ${pays(g.all[0])}` : ''}</option>{/each}
    {#if groups.some((g) => g.old)}<optgroup label={tr`Earlier ones`}>{#each groups.filter((g) => g.old) as g (g.key)}<option value={g.key}>{g.name}</option>{/each}</optgroup>{/if}
    {#if h.free || (model && !mine)}<option value={TYPED}>{tr`Another one, by its name…`}</option>{/if}
  </select></label>
  {#if typing || (model && !mine)}
    <label>{tr`Its exact name`}<input class="field" value={typing ? '' : model} placeholder={h.name === 'codex' ? 'gpt-5.6-sol' : 'claude-opus-5-5'} spellcheck="false" autocomplete="off" onchange={type} onkeydown={(e) => e.key === 'Enter' && (e.preventDefault(), e.target.blur())} /></label>
  {:else if mine && (mine.all.length > 1 || offer.version)}
    <label class="version">{tr`Version`}<select class="field" value={model} onchange={(e) => pick(mine.all.find((o) => o.id === e.target.value))}>{#each mine.all as o (o.id)}<option value={o.id}>{version(o)}{pays(o) ? ` · ${pays(o)}` : ''}{standing(h, o.id) === 'gone' ? ` (${tr`not offered any more`})` : ''}</option>{/each}</select></label>
  {/if}
  {#if levels.length}
    <label>{tr`How hard to think`}<select class="field" value={effort} onchange={(e) => onpick({ model, effort: e.target.value, ultracode })}><option value="">{usual || ((offer ?? first)?.effort ? tr`Usual: ${effortName((offer ?? first).effort)}` : tr`As usual`)}</option>{#each levels as l (l)}<option value={l}>{effortName(l)}</option>{/each}</select></label>
  {:else}<p class="none">{tr`This model has no levels of thinking.`}</p>{/if}
  {#if offer?.pays === 'paid'}<p class="note">{tr`This model costs money for each use, from your balance with the provider.`}</p>{/if}
  {#if stand === 'unproven'}<p class="note">{tr`Not confirmed yet: ${title(h, model)} is not on the maker's list. It counts as confirmed once somebody has worked with it.`}</p>{/if}
  {#if swarm && h.name === 'claude' && (ultracode || !offer || may(offer))}
    <label class="switch"><input type="checkbox" checked={ultracode} onchange={(e) => onpick({ model, effort, ultracode: e.target.checked })} /><span>Ultracode <small class="hint">{ultracode ? tr`Plans the work and has many helpers do it at once. Thorough, and it uses up your turns many times faster.` : tr`off; many helpers at once, uses up turns fast`}</small></span></label>
  {/if}
</div>

<style>
  .model { display: flex; flex-wrap: wrap; gap: 0.6rem; align-items: end; min-width: 0; }
  label:not(.switch) { flex: 1 1 8rem; display: grid; gap: 0.2rem; font-size: var(--tiny); color: var(--dim); font-weight: 400; min-width: 0; }
  .field { color: var(--text); font-size: 0.95rem; min-width: 0; text-overflow: ellipsis; }
  label.version:not(.switch) { flex: 1.5 1 11.5rem; }
  .switch, .note { flex: 1 1 100%; }
  .switch { min-height: 1.8rem; font-size: 0.93rem; }
  .none { flex: 1 1 8rem; font-size: var(--tiny); color: var(--dim); align-self: center; }
  .note { font-size: var(--tiny); color: var(--you-text); }
</style>
