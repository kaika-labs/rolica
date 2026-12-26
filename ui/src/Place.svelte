<script>
  import Icon from './Icon.svelte'
  import Said from './Said.svelte'
  import Modal from './Modal.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { act, get, store } from './store.svelte.js'

  /** A project: what the team remembers of it, and its settings. */
  let { project, onclose } = $props()
  let notes = $state.raw(null)
  let name = $state('')
  let checks = $state('')
  let setup = $state('')
  let links = $state('')
  let desk = $derived(project.kind === 'desk')

  $effect(() => {
    const p = project
    name = p.name
    checks = p.checks.join('\n')
    setup = p.setup.join('\n')
    links = p.links.join('\n')
    get('project.notes', { project: p.id }).then((r) => (notes = r), (e) => ((notes = []), store.toast(e.message)))
  })
  const lines = (s) => s.split('\n').map((x) => x.trim()).filter(Boolean)
  async function save(e) {
    e.preventDefault()
    if (await act('project.edit', { project: project.id, name, checks: lines(checks), setup: lines(setup), links: lines(links) })) store.toast(tr`Saved.`, false)
  }
  async function hide() {
    if (await act('project.edit', { project: project.id, archived: true })) {
      onclose()
      store.begin()
    }
  }
</script>

<Modal title={desk ? tr`What the team remembers from general work` : project.name} {onclose} width="44rem">
  {#if !desk}
    <p class="hint">{project.path}{project.kind === 'git' ? tr`, branch ${project.base_branch}` : ''}</p>
    <form class="stack" onsubmit={save}>
      <label class="f">{tr`Name`}<input class="field" bind:value={name} /></label>
      <details open={project.kind === 'git' && !!(checks || setup)}>
        <summary>{tr`For software projects`}</summary>
        <div class="stack">
          <label class="f">{tr`Checks`}<small>{tr`One command per line. Work is only merged when they pass. If you leave this empty, the leader finds them.`}</small><textarea class="field mono" rows="3" bind:value={checks}></textarea></label>
          <label class="f">{tr`Preparation`}<small>{tr`Runs once in each new working copy, for example npm ci`}</small><textarea class="field mono" rows="2" bind:value={setup}></textarea></label>
          <label class="f">{tr`Shared folders`}<small>{tr`Folders outside Git that the team may read, for example node_modules`}</small><textarea class="field mono" rows="2" bind:value={links}></textarea></label>
        </div>
      </details>
      <div class="row"><button class="btn main">{tr`Save`}</button><Sure onsure={hide} ask={tr`Press again to hide it from the list`}>{tr`Hide this project`}</Sure><span class="hint">{tr`Your files stay as they are. You can show it again under All conversations.`}</span></div>
    </form>
    <h3>{tr`What the team remembers about this project`}</h3>
  {/if}
  {#if notes === null}<p class="dim">{tr`Opening…`}</p>
  {:else if !notes.length}<p class="soft">{tr`Nothing yet. After each mission, what the team learned is checked and noted here, so that the next one goes faster and better.`}</p>{/if}
  {#each notes ?? [] as n (n.file)}
    <details class="card"><summary><Icon name="context-keeper" size={18} /><b class="grow">{n.title}</b>{#if n.stale.length}<small>{tr`may be out of date`}</small>{/if}</summary><Said text={n.body} /></details>
  {/each}
</Modal>

<style>
  summary { cursor: pointer; font-weight: 500; }
  details .stack { padding-top: 0.8rem; }
  h3 { font-weight: 600; margin-top: 0.6rem; }
  .card { padding: 0.75rem 1rem; }
  .card summary { display: flex; align-items: center; gap: 0.7rem; list-style: none; }
  .card[open] summary { margin-bottom: 0.7rem; }
  small { color: var(--you-text); }
</style>
