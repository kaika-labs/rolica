<script>
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Said from './Said.svelte'
  import Modal from './Modal.svelte'
  import Role from './Role.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { ACCESS, LEVEL, count, effortName, harness, span, title, withWhat } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let stats = $state.raw({})
  let errors = $state.raw([])
  let picked = $state('')
  let editing = $state(null)
  let past = $state.raw(null)
  let wish = $state('')
  let role = $derived(store.role(picked))
  let mine = $derived(store.roles.filter((r) => r.status !== 'builtin' && r.name !== 'leader'))
  let given = $derived(store.roles.filter((r) => r.status === 'builtin' && r.name !== 'leader'))

  $effect(() => {
    store.roles
    get('role.list').then((r) => ((stats = r.stats), (errors = r.errors)), () => {})
  })
  async function open(r) {
    picked = r.name
    past = null
    past = await get('role.history', { name: r.name }).catch(() => [])
  }
  async function ask(e) {
    e.preventDefault()
    const text = tr`Please create a new role for the team: ${wish.trim()}. Choose fitting rights, skills and connections, then tell me what the role can do.`
    const r = await act('chat.send', { project: 'desk', text })
    if (r) {
      wish = ''
      store.openChat(r.chat)
    }
  }
  /** The models the role names itself, which count before the user's list. */
  const own = (r) => {
    const all = [...new Set([...Object.keys(r.models), ...Object.keys(r.efforts ?? {})])].map((k) => `${harness(k).name}: ${withWhat(title(store.harness[k], r.models[k]), r.efforts?.[k])}`)
    if (r.effort) all.push(tr`thinks: ${effortName(r.effort)}`)
    return all.length ? ` (${all.join('; ')})` : ''
  }
  const rate = (s) => (s?.judged ? tr`${Math.round((100 * s.first_pass) / s.judged)}% right the first time` : '')
  async function revert(r) {
    if (await act('role.revert', { name: r.name, version: r.version })) store.toast(tr`Back to version ${r.version}.`, false)
    picked = ''
  }
  async function remove() {
    if (await act('role.remove', { name: role.name })) picked = ''
  }
</script>

<div class="page"><div>
  <h1>{tr`Team`}</h1>
  <p>{tr`Each role is somebody with a skill of their own. The leader picks people for each task, creates new ones when needed and helps them get better each time.`}</p>
  <form class="card wish" onsubmit={ask}>
    <Avatar role="leader" size={44} />
    <input class="field" bind:value={wish} placeholder={tr`Who else do you need? For example: somebody who plans lessons for primary school`} aria-label={tr`The person you need`} />
    <button class="btn main" disabled={!wish.trim()}>{tr`Have it made`}</button>
    <button type="button" class="btn" onclick={() => (editing = {})}>{tr`Write it yourself`}</button>
  </form>
  {#each errors as e}<p class="bad"><Icon name="warn" size={18} />{e}</p>{/each}

  {#each [[tr`People your team made or changed`, mine], [tr`People who come with Rolica`, given]] as [title, list]}
    {#if list.length}
      <h2>{title}</h2>
      <div class="grid">
        {#each list as r (r.name)}
          <button class="card one" onclick={() => open(r)}>
            <Avatar role={r.name} size={46} />
            <span class="grow"><b>{r.title}</b><small>{stats[r.name]?.done ? tr`${stats[r.name].done} {0:task|tasks}${rate(stats[r.name]) ? `, ${rate(stats[r.name])}` : ''}` : r.gate ? tr`Checker` : ACCESS[r.access][0]}</small></span>
            {#if r.version > 1}<small class="ver">{tr`version ${r.version}`}</small>{/if}
          </button>
        {/each}
      </div>
    {/if}
  {/each}
</div></div>

{#if role}
  {@const s = stats[role.name]}
  <Modal title={role.title} onclose={() => (picked = '')} width="46rem">
    <p class="soft">{role.description}</p>
    {#if role.why}<p class="why"><Icon name="skill" size={18} />{role.version > 1 ? (role.by === 'leader' ? tr`Last changed by the leader` : tr`Last change`) : tr`Why this role exists`}: {role.why}</p>{/if}
    <dl>
      <dt>{tr`Rights`}</dt><dd>{ACCESS[role.access][1]}{role.gate ? tr`. May ask for work to be done again` : ''}</dd>
      <dt>{tr`Uses the AI`}</dt><dd>{role.harnesses.map((h) => harness(h).name).join(tr`, then `) || tr`Chosen by the turns that are left`}{own(role)}</dd>
      {#if role.difficulty}<dt>{tr`Difficulty`}</dt><dd>{LEVEL[role.difficulty]}</dd>{/if}
      {#if role.skills.length}<dt>{tr`Skills`}</dt><dd>{role.skills.join(', ')}</dd>{/if}
      {#if role.mcps.length}<dt>{tr`Connections`}</dt><dd>{role.mcps.join(', ')}</dd>{/if}
      {#if role.plugins.length}<dt>{tr`Extensions`}</dt><dd>{role.plugins.join(', ')}</dd>{/if}
      {#if role.tools.length}<dt>{tr`May only use`}</dt><dd><code>{role.tools.join(', ')}</code></dd>{/if}
      {#if role.deny.length}<dt>{tr`May not use`}</dt><dd><code>{role.deny.join(', ')}</code></dd>{/if}
      {#if role.paths.length}<dt>{tr`May only change`}</dt><dd><code>{role.paths.join(', ')}</code></dd>{/if}
      {#if s?.tasks}<dt>{tr`Work done`}</dt><dd>{tr`${s.done}/${s.tasks} tasks${rate(s) ? `, ${rate(s)}` : ''}, ${span(s.seconds * 1000)}${s.tokens ? `, ${count(s.tokens)} token` : ''}`}</dd>{/if}
    </dl>
    <details><summary>{tr`Full job description`}</summary><Said text={role.body} /></details>
    {#if past?.length}
      <details><summary>{tr`${past.length} earlier {0:version|versions}`}</summary>
        {#each past as r (r.version)}<div class="row past"><span class="grow">{tr`Version ${r.version}${r.by === 'leader' ? tr`, written by the leader` : ''}${r.why ? `: ${r.why}` : ''}`}</span><button class="btn small" onclick={() => revert(r)}><Icon name="undo" size={16} />{tr`Use again`}</button></div>{/each}
      </details>
    {/if}
    <div class="row wrap"><button class="btn main" onclick={() => ((editing = role), (picked = ''))}><Icon name="edit" size={17} />{tr`Edit`}</button>{#if role.status !== 'builtin'}<Sure onsure={remove} ask={tr`Press again to delete`}><Icon name="trash" size={17} />{tr`Delete`}</Sure>{/if}</div>
  </Modal>
{/if}
{#if editing}<Role role={editing} onclose={() => (editing = null)} />{/if}

<style>
  .wish { display: flex; align-items: center; gap: 0.8rem; padding: 0.9rem 1.1rem; margin-top: 1.5rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(17.5rem, 100%), 1fr)); gap: 0.7rem; }
  .one { display: flex; align-items: center; gap: 1rem; padding: 0.9rem 1rem; transition: border-color 0.15s, transform 0.2s var(--ease); }
  .one:hover { border-color: var(--line2); transform: translateY(-1px); }
  b { display: block; font-weight: 600; line-height: 1.35; }
  small { display: block; color: var(--dim); font-size: var(--tiny); }
  .ver { align-self: start; }
  .bad { display: flex; gap: 0.6rem; color: var(--bad); margin-top: 1rem; }
  .why { display: flex; gap: 0.6rem; align-items: center; background: var(--run-soft); color: var(--run); padding: 0.6rem 0.9rem; border-radius: 0.7rem; font-size: 0.94rem; }
  dl { display: grid; grid-template-columns: 9rem 1fr; gap: 0.5rem 1rem; margin: 0; }
  dt { color: var(--dim); }
  dd { margin: 0; overflow-wrap: anywhere; }
  summary { padding: 0.4rem 0; cursor: pointer; font-weight: 500; }
  details[open] summary { margin-bottom: 0.7rem; }
  .past { padding: 0.4rem 0; border-top: 1px solid var(--line); font-size: 0.94rem; }
  @container (max-width: 45rem) { .wish { flex-wrap: wrap; } dl { grid-template-columns: 1fr; gap: 0.1rem; } dd { margin-bottom: 0.6rem; } }
</style>
