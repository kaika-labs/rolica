<script>
  import { untrack } from 'svelte'
  import Diff from './Diff.svelte'
  import Grip from './Grip.svelte'
  import Icon from './Icon.svelte'
  import { look } from './look.svelte.js'
  import { pop } from './motion.js'
  import Md from './Md.svelte'
  import Preview from './Preview.svelte'
  import Said from './Said.svelte'
  import Sure from './Sure.svelte'
  import { tr } from './lang.svelte.js'
  import { TASK, fileKind, missionState, parseDiff, span } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let { mission, onclose } = $props()
  let project = $derived(store.project[mission.project])
  let tasks = $derived(store.tasks(mission.id))
  let files = $state.raw(null)
  let bases = $state.raw({})
  let version = $state('')
  let cut = $state(false)
  let picked = $state('')
  let how = $state('view')
  let comments = $state([])
  let text = $state('')
  let asking = $state(false)
  let busy = $state(false)
  let active = $derived(mission.status === 'in_review' && !mission.changes_requested)
  let stale = $derived(active && version && version !== mission.review)
  let file = $derived(files?.find((f) => f.id === picked))
  let several = $derived(new Set((files ?? []).map((f) => f.project)).size > 1)
  let taken = $derived(mission.status === 'merged' && !mission.undone)
  let place = $derived(project?.kind === 'desk' ? tr`the folder General work` : tr`the project ${project?.name}`)

  let turn = 0
  async function load() {
    const id = mission.id
    const me = ++turn
    try {
      const r = await get('mission.diff', { id })
      const at = {}
      for (const p of r.parts) at[p.project] = new URL((await get('mission.preview', { id, project: p.project })).url).pathname
      if (me !== turn) return
      if (version && version !== r.version && comments.length) {
        // Line numbers belong to the old version; keep the words.
        text = [text.trim(), ...comments.map((c) => `${c.file}:${c.line} ${c.text}`)].filter(Boolean).join('; ')
        comments = []
      }
      // What the team noted for itself comes last.
      const notes = (f) => f.path.startsWith('.rolica/')
      files = r.parts.flatMap((p) => parseDiff(p.diff).map((f) => ({ ...f, id: `${p.project}:${f.path}`, project: p.project, home: p.name, git: p.kind === 'git' }))).sort((a, b) => notes(a) - notes(b))
      bases = at
      cut = r.parts.some((p) => p.cut)
      version = r.version
      if (!files.some((f) => f.id === picked)) pick(files.find((f) => f.status !== 'D' && ['doc', 'web', 'image', 'pdf'].includes(fileKind(f.path)) && !f.path.startsWith('.')) ?? files.find((f) => f.status !== 'D') ?? files[0])
    } catch (e) {
      files = []
      store.toast(e.message)
    }
  }
  // Only opening a result loads it. When the team changes something meanwhile,
  // the user is told and decides when to see the new version.
  $effect(() => {
    if (mission.id) untrack(load)
  })
  function pick(f) {
    if (!f) return
    picked = f.id
    // Code is judged by its changes, everything else by how it looks.
    how = f.status === 'D' || (f.git && ['code', 'text'].includes(fileKind(f.path))) ? 'diff' : 'view'
  }
  const address = (f) => bases[f.project] + f.path.split('/').map(encodeURIComponent).join('/')
  const name = (p) => p.split('/').at(-1)
  const folder = (p) => p.split('/').slice(0, -1).join(' / ')

  async function changes() {
    busy = true
    if (await act('mission.changes', { id: mission.id, text, comments })) onclose()
    busy = false
  }
  async function accept() {
    busy = true
    const r = await act('mission.accept', { id: mission.id, version })
    if (r?.result === 'resync') store.toast(tr`The project has just changed. The team is merging and checking again, and you will be asked once more.`, false)
    else if (r) store.toast(tr`The result is now in ${place}.`, false)
    if (r?.result === 'resync') onclose()
    busy = false
  }
  async function undo() {
    if (await act('mission.undo', { id: mission.id })) store.toast(tr`Undone. Everything is as it was before.`, false)
  }
  const show = (n) => {
    n.showModal()
    return () => n.close()
  }
  const focus = (n) => n.focus()
  /** Files that tools run by themselves deserve a second look. */
  const RUNS = /^(\.github\/|\.gitlab-ci|\.claude\/|\.mcp\.json|\.husky\/|\.vscode\/|\.envrc|\.gitattributes|\.gitmodules)|(^|\/)(package\.json|build\.rs|Makefile|setup\.py|conftest\.py)$/
  const MARK = { A: [tr`new`, 'var(--ok)'], D: [tr`deleted`, 'var(--bad)'], R: [tr`renamed`, 'var(--note)'], M: [tr`changed`, 'var(--dim)'] }
  const old = (c) => mission.parts.some((p) => p.project === c.project && p.broken_before.includes(c.command))
</script>

<dialog {@attach show} transition:pop={{ y: 14, scale: 0.985 }} aria-label={tr`Result`} oncancel={(e) => (e.preventDefault(), onclose())}>
  <header>
    <div class="grow"><h1 class="cut">{mission.title}</h1><p style:color={missionState(mission).color}>{missionState(mission).text}</p></div>
    <button class="btn quiet" onclick={onclose}><Icon name="close" size={18} />{tr`Close`}</button>
  </header>
  <div class="body" style:--nav={look.wide('result', '23rem')}>
    <div class="left"><Grip name="result" min={14} max={60} label={tr`Width of the list`} /><nav>
      <Md text={mission.summary || mission.goal} />
      {#if mission.how_to_test}<h2>{tr`How to try it`}</h2><Md text={mission.how_to_test} />{/if}
      <h2>{files?.length ? tr`${files.length} {0:file|files}` : tr`Files`}</h2>
      {#if files && !files.length}<p class="dim">{tr`This work created or changed no files.`}</p>{/if}
      {#each files ?? [] as f, i (f.id)}
        {#if several && f.project !== files[i - 1]?.project}<h3>{f.home}</h3>{/if}
        <button class="f" class:on={f.id === picked} onclick={() => pick(f)} title={f.path}>
          <Icon name={fileKind(f.path) === 'image' ? 'image' : 'file'} size={19} />
          <span class="grow"><b class="cut">{name(f.path)}</b>{#if folder(f.path)}<small class="cut">{folder(f.path)}</small>{/if}</span>
          <small style:color={MARK[f.status][1]}>{MARK[f.status][0]}</small>
        </button>
      {/each}
      {#if mission.checks.length}
        <h2>{tr`Automatic checks`}</h2>
        {#each mission.checks as c}
          <details><summary><i style:background={c.ok ? 'var(--ok)' : 'var(--bad)'}></i><code class="cut grow">{c.command}</code><small>{c.new?.length ? tr`has new failures` : c.ok ? span(c.seconds * 1000) : old(c) ? tr`failed before` : tr`failed`}</small></summary><pre>{c.output || tr`(nothing)`}</pre></details>
        {/each}
      {/if}
      <h2>{tr`What the team did`}</h2>
      {#each tasks as t (t.id)}
        <details><summary><i style:background={TASK[t.status].color}></i><span class="cut grow">{t.title}</span><small>{t.gate && t.status === 'done' ? tr`passed` : t.status === 'cancelled' ? tr`dropped` : ''}</small></summary>
          {#if t.status === 'cancelled'}<p class="soft">{t.waiting}</p>{:else if t.report}{#if t.report.summary_local}<p>{t.report.summary_local}</p>{/if}<Said text={t.report.summary} />{/if}</details>
      {/each}
    </nav></div>
    <main>
      {#if cut}<p class="warn"><Icon name="warn" size={18} />{tr`There are too many changes, so only the first part is shown.`}</p>{/if}
      {#if files === null}<p class="dim pad">{tr`Opening the result…`}</p>
      {:else if file}
        <div class="fh">
          <div class="grow"><b class="cut">{name(file.path)}</b>{#if RUNS.test(file.path)}<small class="auto">{tr`The computer may run this file by itself, so look at it closely`}</small>{/if}</div>
          {#if file.status !== 'D'}
            <div class="how" role="group">{#each [['view', tr`Look`], ['diff', tr`Changes`]] as [k, n]}<button class:on={how === k} aria-pressed={how === k} onclick={() => (how = k)}>{n}</button>{/each}</div>
            <a class="btn small quiet" href="{address(file)}?save" download title={tr`Save a copy`}><Icon name="save" size={17} />{tr`Save`}</a>
          {/if}
        </div>
        <div class="see">
          {#key file.id + how}
            {#if how === 'view' && file.status !== 'D'}<Preview path={file.path} url={address(file)} />
            {:else}<Diff {file} {comments} onadd={active ? (c) => comments.push(c) : null} onremove={(c) => (comments = comments.filter((x) => x !== c))} />{/if}
          {/key}
        </div>
      {/if}
    </main>
  </div>
  {#if active || taken || mission.undone}
    <footer>
      {#if active && mission.note}<p class="warn"><Icon name="warn" size={18} />{mission.note}</p>{/if}
      {#if stale}<p class="grow">{tr`The team has just finished a newer version.`}</p><button class="btn main big" onclick={load}>{tr`See the new version`}</button>
      {:else if active}
        {#if asking || comments.length}
          <input class="field grow" bind:value={text} {@attach focus} placeholder={tr`What would you like to change? In your own words`} onkeydown={(e) => e.key === 'Enter' && !e.isComposing && text.trim() && changes()} />
          <button class="btn quiet" onclick={() => ((asking = false), (comments = []))}>{tr`Never mind`}</button>
          <button class="btn main big" disabled={busy || (!text.trim() && !comments.length)} onclick={changes}>{tr`Ask for changes${comments.length ? tr` (${comments.length} {0:comment|comments})` : ''}`}</button>
        {:else}
          <p class="grow soft">{tr`The result goes into ${place}. You can still undo it afterwards.`}</p>
          <button class="btn big" onclick={() => (asking = true)}>{tr`Ask for changes`}</button>
          <button class="btn main big" disabled={busy || files === null} onclick={accept}><Icon name="check" size={20} />{busy ? tr`Taking it over…` : tr`Take the result`}</button>
        {/if}
      {:else if taken}
        <p class="grow got"><Icon name="check" size={20} />{tr`The result is in ${place}.`}</p>
        <Sure cls="btn quiet" ask={tr`Press again to undo`} onsure={undo}><Icon name="undo" size={18} />{tr`Undo`}</Sure>
        <button class="btn main big" onclick={() => act('project.open', { project: file?.project ?? mission.project, path: file && file.status !== 'D' ? file.path.split('/').slice(0, -1).join('/') : '' })}><Icon name="folder" size={19} />{tr`Open folder`}</button>
      {:else}<p class="grow soft">{tr`You have undone this result. The files here are only kept to look at.`}</p>{/if}
    </footer>
  {/if}
</dialog>

<style>
  dialog { width: min(96vw, 100rem); height: min(95vh, 76rem); max-width: none; max-height: none; flex-direction: column; overflow: hidden; }
  dialog[open] { display: flex; }
  header { display: flex; align-items: center; gap: 1rem; padding: 0.8rem 0.8rem 0.8rem 1.6rem; border-bottom: 1px solid var(--line); flex: none; }
  h1 { font-weight: 700; font-size: 1.25rem; letter-spacing: -0.01em; }
  header p { font-size: 0.92rem; font-weight: 500; }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: min(var(--nav), 60vw) minmax(0, 1fr); }
  .left { position: relative; min-width: 0; min-height: 0; }
  nav { height: 100%; overflow-y: auto; padding: 1.1rem 1.4rem; border-right: 1px solid var(--line); overflow-wrap: anywhere; }
  h2 { font-weight: 600; margin: 1.6rem 0 0.4rem; }
  h3 { color: var(--dim); font-size: 0.88rem; margin: 0.6rem 0 0.2rem; }
  b { font-weight: 600; }
  .f { display: flex; align-items: center; gap: 0.75rem; width: calc(100% + 1.4rem); margin: 0 -0.7rem; padding: 0.5rem 0.7rem; border-radius: 0.7rem; color: var(--soft); }
  .f:hover { background: var(--raise); }
  .f.on { background: var(--lift); color: var(--text); }
  .f b { display: block; font-weight: 500; }
  small { display: block; color: var(--dim); font-size: var(--tiny); }
  main { background: var(--bg); display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .fh { display: flex; align-items: center; gap: 0.7rem; padding: 0.6rem 1.2rem; flex: none; }
  .fh b { display: block; }
  .auto { color: var(--you-text); }
  .how { display: flex; border: 1px solid var(--line2); border-radius: 0.65rem; overflow: hidden; background: var(--panel); }
  .how button { padding: 0.35rem 0.9rem; font-size: 0.92rem; font-weight: 500; color: var(--soft); }
  .how .on { background: var(--lift); color: var(--text); }
  a { text-decoration: none; }
  .see { flex: 1; min-height: 0; overflow: auto; background: var(--panel); border-top: 1px solid var(--line); }
  details summary { list-style: none; display: flex; gap: 0.65rem; align-items: center; cursor: pointer; padding: 0.25rem 0; }
  details i { width: 0.55rem; height: 0.55rem; border-radius: 50%; flex: none; }
  details[open] { padding-bottom: 0.6rem; }
  details pre { white-space: pre-wrap; max-height: 18rem; overflow: auto; background: var(--bg); padding: 0.6rem 0.75rem; border-radius: 0.6rem; font-size: var(--tiny); margin: 0.3rem 0; }
  footer { display: flex; align-items: center; flex-wrap: wrap; gap: 0.7rem; padding: 0.9rem 1.6rem; border-top: 1px solid var(--line2); flex: none; }
  .warn { display: flex; gap: 0.6rem; align-items: center; color: var(--you-text); background: var(--you-soft); padding: 0.5rem 1rem; border-radius: 0.6rem; }
  main .warn { margin: 0.8rem 1.2rem 0; }
  footer .warn { flex-basis: 100%; }
  .got { display: flex; gap: 0.6rem; align-items: center; color: var(--ok); font-weight: 500; }
  .pad { padding: 1.2rem; }
  footer .field { min-width: 14rem; }
  @container (max-width: 53.75rem) { dialog { width: 100vw; height: 100vh; border-radius: 0; border: 0; } .body { display: block; overflow-y: auto; } nav { border-right: 0; overflow: visible; height: auto; } .left > :global(.grip) { display: none; } .see { overflow: visible; } }
  @container (max-width: 35rem) { footer { padding: 0.8rem 1.1rem; } footer > p { flex: 1 0 100%; } footer > :global(.btn) { flex: 1; } }
</style>
