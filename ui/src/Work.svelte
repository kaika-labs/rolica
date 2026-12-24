<script>
  import Chat from './Chat.svelte'
  import Flow from './Flow.svelte'
  import Icon from './Icon.svelte'
  import Place from './Place.svelte'
  import Plan from './Plan.svelte'
  import Step from './Step.svelte'
  import Steps from './Steps.svelte'
  import Sure from './Sure.svelte'
  import Talk from './Talk.svelte'
  import Timeline from './Timeline.svelte'
  import { tr } from './lang.svelte.js'
  import { missionState } from './lib.js'
  import { look } from './look.svelte.js'
  import { act, store } from './store.svelte.js'

  let v = $derived(store.view)
  let project = $derived(store.project[v.project])
  let mission = $derived(store.mission[v.mission])
  let tasks = $derived(mission ? store.tasks(mission.id) : [])
  let done = $derived(tasks.filter((t) => ['done', 'cancelled'].includes(t.status)).length)
  let s = $derived(mission && missionState(mission))
  let notes = $derived(mission ? Object.values(store.note).filter((n) => n.mission === mission.id) : [])
  /** A map needs room. */
  let inner = $state(1024)
  let wide = $derived(inner > 6.4 * look.size)
  let below = $state('')
  let about = $state(false)
  let result = $derived(mission && (mission.review || ['merged', 'in_review'].includes(mission.status)))
</script>

<svelte:window bind:innerWidth={null, (w) => (inner = w)} />
{#if mission}
  <div class="work">
    <section class="mission">
      <header>
        <button class="btn quiet square" aria-label={tr`Close this mission`} title={tr`Back to the conversation`} onclick={() => ((v.mission = ''), (v.task = ''))}><span class="back"><Icon name="chevron" size={19} /></span></button>
        <div class="grow"><h1 class="cut" title={mission.goal}>{mission.title}</h1><p class="cut" style:color={s.color}>{s.text}{#if tasks.length && mission.approved_version}<span class="dim num"> {tr`· ${done}/${tasks.length} tasks done`}</span>{/if}</p></div>
        {#if wide}<div class="shape" role="group" aria-label={tr`View`}>
          <button class:on={look.shape === 'map'} aria-pressed={look.shape === 'map'} title={tr`Diagram`} onclick={() => look.set('shape', 'map')}><Icon name="map" size={18} /></button>
          <button class:on={look.shape === 'steps'} aria-pressed={look.shape === 'steps'} title={tr`List`} onclick={() => look.set('shape', 'steps')}><Icon name="list" size={18} /></button>
        </div>{/if}
        {#if ['running', 'wrapping_up'].includes(mission.status)}
          <button class="btn small" onclick={() => act(mission.paused ? 'mission.resume' : 'mission.pause', { id: mission.id })}><Icon name={mission.paused ? 'play' : 'pause'} size={16} />{mission.paused ? tr`Go on` : tr`Pause`}</button>
        {/if}
        {#if ['running', 'wrapping_up', 'in_review'].includes(mission.status)}<Sure cls="btn small quiet danger" ask={tr`Press again to cancel`} onsure={() => act('mission.cancel', { id: mission.id })}>{mission.status === 'in_review' ? tr`No longer needed` : tr`Cancel`}</Sure>{/if}
        {#if result}<button class="btn {s.yours ? 'main' : ''}" onclick={() => (v.review = mission.id)}><Icon name="eye" size={18} />{tr`See the result`}</button>{/if}
      </header>
      {#if mission.note && mission.status !== 'in_review'}<p class="note"><Icon name="warn" size={18} />{mission.note}</p>{/if}
      <div class="stage">
        {#if look.shape === 'map' && tasks.length && wide}<Flow {mission} inset={mission.status === 'awaiting_approval' ? 125 : 0} />{:else}<Steps {mission} />{/if}
        <!-- In a narrow window the same question stands in the chat right below. -->
        {#if mission.status === 'awaiting_approval' && wide}<div class="ask"><Plan {mission} version={mission.plan_version} brief /></div>{/if}
        <Step />
      </div>
      {#if mission.approved_version}
        <div class="below">
          <div class="tabs">
            <button class:on={below === 'time'} aria-expanded={below === 'time'} onclick={() => (below = below === 'time' ? '' : 'time')}><Icon name="clock" size={17} />{tr`Time`}</button>
            <button class:on={below === 'talk'} aria-expanded={below === 'talk'} onclick={() => (below = below === 'talk' ? '' : 'talk')}><Icon name="chat" size={17} />{tr`Talk in the team`}{#if notes.length}<b class="num">{notes.length}</b>{/if}</button>
          </div>
          {#if below === 'time'}<Timeline {mission} />{:else if below === 'talk'}<Talk {mission} {notes} />{/if}
        </div>
      {/if}
    </section>
    <Chat narrow />
  </div>
{:else if project}
  <div class="plain">
    <div class="top">
      <div class="grow cut"><b class="cut">{project.kind === 'desk' ? tr`General work` : project.name}</b></div>
      <button class="btn small quiet" onclick={() => act('project.open', { project: project.id })}><Icon name="folder" size={17} />{tr`Open folder`}</button>
      <button class="btn small quiet" onclick={() => (about = true)}><Icon name="system" size={17} />{project.kind === 'desk' ? tr`Notes` : tr`Project settings`}</button>
    </div>
    <div class="talk"><Chat /></div>
  </div>
{/if}
{#if about && project}<Place {project} onclose={() => (about = false)} />{/if}

<style>
  .work { height: 100%; display: grid; grid-template-columns: minmax(0, 1fr) clamp(21rem, 27vw, 29rem); }
  .mission { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  header { display: flex; align-items: center; gap: 0.6rem; min-height: 4rem; padding: 0.4rem 1rem 0.4rem 0.5rem; border-bottom: 1px solid var(--line); background: var(--panel); flex: none; }
  .back { transform: rotate(180deg); }
  h1 { font-weight: 700; font-size: 1.12rem; letter-spacing: -0.01em; line-height: 1.35; }
  header p { font-size: 0.89rem; font-weight: 500; }
  .shape { display: flex; border: 1px solid var(--line2); border-radius: 0.65rem; overflow: hidden; }
  .shape button { display: grid; place-items: center; width: 2.7rem; height: 2.4rem; color: var(--dim); }
  .shape .on { background: var(--lift); color: var(--text); }
  .note { display: flex; gap: 0.7rem; align-items: center; padding: 0.6rem 1.2rem; background: var(--you-soft); color: var(--you-text); font-weight: 500; font-size: 0.94rem; }
  .stage { flex: 1; min-height: 0; position: relative; overflow: hidden; }
  .ask { position: absolute; left: 50%; bottom: 1.2rem; transform: translateX(-50%); width: min(40rem, calc(100% - 2rem)); }
  .below { border-top: 1px solid var(--line); background: var(--panel); flex: none; }
  .tabs { display: flex; gap: 0.3rem; padding: 0.35rem 0.7rem; }
  .tabs button { white-space: nowrap; display: flex; align-items: center; gap: 0.5rem; padding: 0.35rem 0.75rem; border-radius: 0.6rem; font-size: 0.9rem; font-weight: 500; color: var(--soft); }
  .tabs button:hover, .tabs .on { background: var(--raise); color: var(--text); }
  .tabs b { font-size: 0.78rem; background: var(--run-soft); color: var(--run); padding: 0 0.42rem; border-radius: 0.5rem; }
  .plain { height: 100%; display: flex; flex-direction: column; }
  .top { display: flex; align-items: center; gap: 0.3rem; padding: 0.75rem 1rem 0 1.6rem; }
  .top b { font-size: 1.2rem; font-weight: 700; letter-spacing: -0.01em; display: block; }
  .talk { flex: 1; min-height: 0; }
  @container (max-width: 67.5rem) {
    /* With large letters both would get too low to read; then the page scrolls. */
    .work { grid-template: minmax(18rem, 1.25fr) minmax(16rem, 1fr) / minmax(0, 1fr); overflow-y: auto; }
  }
  @container (max-width: 40rem) { header { flex-wrap: wrap; } header > .grow { flex-basis: calc(100% - 4rem); } }
</style>
