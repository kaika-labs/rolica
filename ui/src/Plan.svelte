<script>
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { LEVEL, harness, withWhat } from './lib.js'
  import { act, store } from './store.svelte.js'

  /** The plan as the user decides on it: who does what, and what the team would be allowed to do. */
  let { mission, version, title, brief = false } = $props()
  let now = $derived(mission?.plan_version === version)
  let open = $derived(now && mission.status === 'awaiting_approval')
  let tasks = $derived(mission ? store.tasks(mission.id) : [])
  let busy = $state(false)
  $effect(() => {
    if (open) store.askWho(mission.id)
  })
  /** "Hard · Claude · Opus 5.6, high" */
  const by = (t) => {
    const w = store.who[t.id]
    return w ? [LEVEL[w.difficulty], w.cli && harness(w.cli).name, withWhat(w.title || tr`the usual model`, w.effort, w.ultracode)].filter(Boolean).join(' · ') : ''
  }

  let allowed = $derived.by(() => {
    if (!mission) return []
    const g = mission.grants
    const out = []
    const places = g.projects.filter((p) => p !== mission.project).map((p) => store.project[p]?.name).filter(Boolean)
    if (places.length) out.push(['folder', tr`Works in ${places.join(', ')} as well`])
    for (const r of g.reach) out.push([r.write ? 'edit' : 'eye', r.write ? tr`Changes things directly in ${r.path}` : tr`Reads ${r.path}`, r.write])
    if (g.mcps.length) out.push(['link', tr`Uses the connection ${g.mcps.join(', ')}`])
    if (g.plugins.length) out.push(['box', tr`Uses the extension ${g.plugins.join(', ')}`])
    if (g.unchecked) out.push(['eye', tr`Hands over the result without anybody checking it`, true])
    return out
  })
  async function decide(action, args) {
    busy = true
    await act(action, { id: mission.id, version, ...args })
    busy = false
  }
</script>

<article class="card" class:open class:brief>
  <button class="head" disabled={!mission} onclick={() => store.openMission(mission.id)}><small>{brief ? tr`Is this plan all right?` : open ? tr`A plan waits for your approval` : tr`Plan${version > 1 ? tr`, version ${version}` : ''}`}</small><b>{brief ? tasks.length > 1 ? tr`${tasks.length} {0:task|tasks}, in the order of the diagram` : tr`One task` : title}</b></button>
  {#if !mission}<p class="dim">{tr`This plan is gone.`}</p>
  {:else if !now}<p class="dim">{tr`There is a newer version.`}</p>
  {:else if open}
    {#if !brief}{#if mission.goal}<p class="goal">{mission.goal}</p>{/if}<ol>
      {#each tasks as t (t.id)}
        <li><button onclick={() => (store.openMission(mission.id), (store.view.task = t.id))}>
          <Avatar role={t.role} size={30} /><span class="grow"><span>{t.title}</span><small>{store.role(t.role)?.title ?? t.role}</small>{#if by(t)}<small class="by">{by(t)}</small>{/if}</span>
        </button></li>
      {/each}
    </ol>{/if}
    {#if allowed.length}<div class="allow"><b>{tr`When you agree, the team may:`}</b>{#each allowed as [icon, text, big]}<p class:big><Icon name={icon} size={17} />{text}</p>{/each}</div>{/if}
    <div class="acts">
      <button class="btn main" disabled={busy} onclick={() => decide('mission.approve')}><Icon name="check" size={18} />{tr`Agree, start`}</button>
      <button class="btn" onclick={() => (store.view.revise = `${mission.id}:${mission.plan_version}`)}>{tr`Change it`}</button>
      <button class="btn quiet" disabled={busy} onclick={() => decide('mission.reject', { text: '' })}>{tr`Drop`}</button>
    </div>
  {:else}<p class="dim">{tr`${tasks.length} {0:task|tasks} · ${mission.status === 'rejected' ? tr`you dropped it` : tr`you agreed`}`}</p>{/if}
</article>

<style>
  .card { padding: 1rem 1.1rem; display: grid; gap: 0.8rem; min-width: 0; animation: rise 0.35s var(--ease) backwards; }
  .open { border-color: var(--you); background: var(--you-soft); }
  b { font-weight: 600; }
  .head { display: grid; overflow-wrap: anywhere; }
  small { display: block; color: var(--dim); font-size: var(--tiny); }
  .open .head small { color: var(--you-text); font-weight: 600; }
  .by { color: var(--soft); }
  .goal { color: var(--soft); font-size: 0.95rem; line-height: 1.45; white-space: pre-line; overflow-wrap: anywhere; max-height: 14rem; overflow-y: auto; }
  ol { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.15rem; }
  li button { width: 100%; display: flex; align-items: center; gap: 0.75rem; padding: 0.4rem 0.5rem; margin: 0 -0.5rem; border-radius: 0.6rem; line-height: 1.35; }
  li button:hover { background: color-mix(in srgb, var(--you) 15%, transparent); }
  .allow { display: grid; gap: 0.3rem; font-size: 0.93rem; border-top: 1px solid color-mix(in srgb, var(--you) 40%, transparent); padding-top: 0.8rem; }
  .allow p { display: flex; gap: 0.6rem; align-items: center; color: var(--soft); overflow-wrap: anywhere; }
  .allow .big { color: var(--text); font-weight: 600; }
  .brief.open { grid-template-columns: minmax(0, 1fr) auto; align-items: center; background: color-mix(in srgb, var(--you-soft) 88%, var(--panel)); box-shadow: 0 0.8rem 2.5rem var(--shade); }
  .brief .allow { grid-area: 2 / 1 / 3 / 3; }
  .acts { display: flex; flex-wrap: wrap; gap: 0.5rem; }
</style>
