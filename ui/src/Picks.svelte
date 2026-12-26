<script>
  import Icon from './Icon.svelte'
  import Model from './Model.svelte'
  import { tr } from './lang.svelte.js'
  import { clock, harness, LEVEL, LEVELS } from './lib.js'
  import { act, store } from './store.svelte.js'

  /** Which models of one assistant the team uses for easy and for hard work. */
  let { h } = $props()
  let rows = $derived(h.picks)
  /** A maker's new models often need its newest program. */
  let piece = $derived(store.setup?.pieces?.find((p) => p.name === h.name && p.update))
  /** Counts what was refused, so that the fields go back to what is true. */
  let refused = $state(0)
  const line = (r) => `${r.level} ${r.model || '-'} ${r.effort || '-'}${r.ultracode ? ' ultracode' : ''}`
  async function save(next) {
    const had = rows
    rows = next.toSorted((a, b) => LEVELS.indexOf(a.level) - LEVELS.indexOf(b.level))
    if (!(await act('cli.models', { name: h.name, picks: rows.map(line) }))) {
      rows = had
      refused++
    }
  }
  const change = (i, x) => save(rows.map((r, n) => (n === i ? { ...r, standing: 'ok', ...x } : r)))
  /** The first difficulty without a line of its own, else another one for hard work. */
  const add = () => save([...rows, { level: LEVELS.find((l) => !rows.some((r) => r.level === l)) ?? 'hard', model: '', effort: '', ultracode: false }])
</script>

<div class="picks">
  <div><b>{tr`AI models by difficulty`}</b><small>{h.own_picks ? tr`The leader rates how difficult each task is, and this list says who works on it. With two lines of the same difficulty, the second one steps in when the first has no turns left.` : tr`The leader rates how difficult each task is, and this list says who works on it. This is a suggestion: change a line and it becomes your own list.`}</small></div>
  {#key refused}
    {#each rows as r, i (i)}
      <div class="one">
        <label>{tr`Work`}<select class="field" value={r.level} onchange={(e) => change(i, { level: e.target.value })}>{#each LEVELS as l (l)}<option value={l}>{LEVEL[l]}</option>{/each}</select></label>
        <Model {h} model={r.model} effort={r.effort} ultracode={r.ultracode} swarm onpick={(x) => change(i, x)} />
        <button class="btn small quiet square" disabled={rows.length < 2} aria-label={tr`Remove this line`} title={tr`Remove this line`} onclick={() => save(rows.filter((_, n) => n !== i))}><Icon name="trash" size={16} /></button>
        {#if r.standing === 'gone'}<p>{r.instead ? tr`${r.title} is not offered any more. ${r.instead} works in its place, and your choice stays as it is.` : tr`${r.title} is not offered any more, so another line of this list is used.`}</p>{/if}
      </div>
    {/each}
  {/key}
  {#if h.listed_at}<small>{tr`This is what the maker offered at ${clock(h.listed_at)}. Rolica asks again every few minutes, and whenever you open this.`}{#if piece}{' '}{tr`Version ${piece.newest} of ${harness(h.name).name} is out. New models often need it, so update it above.`}{/if}</small>{/if}
  <div class="row wrap"><button class="btn small" onclick={add}><Icon name="plus" size={16} />{tr`Add a line`}</button>{#if h.own_picks}<button class="btn small quiet" onclick={() => save([])}>{tr`Back to the suggestion`}</button>{/if}</div>
</div>

<style>
  .picks { display: grid; gap: 0.7rem; min-width: 0; }
  b { font-weight: 600; font-size: 0.94rem; }
  small { display: block; color: var(--dim); font-size: var(--tiny); line-height: 1.45; }
  .one { display: grid; grid-template-columns: 7.5rem minmax(0, 1fr) auto; gap: 0.6rem; align-items: end; padding: 0.7rem 0; border-top: 1px solid var(--line); }
  .one > :global(.model) { align-self: start; }
  .one > label, .one > button { align-self: start; }
  .one > button { margin-top: 1.55rem; }
  label { display: grid; gap: 0.2rem; font-size: var(--tiny); color: var(--dim); }
  .field { color: var(--text); font-size: 0.95rem; }
  .one p { grid-column: 1 / -1; color: var(--you-text); font-size: var(--tiny); }
  @container (max-width: 40rem) { .one { grid-template-columns: minmax(0, 1fr) auto; } .one > :global(.model) { grid-area: 2 / 1 / 3 / 3; } }
</style>
