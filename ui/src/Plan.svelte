<script>
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import { act, store } from './store.svelte.js'

  /** The plan as the user decides on it: who does what, and what the team would be allowed to do. */
  let { mission, version, title, brief = false } = $props()
  let now = $derived(mission?.plan_version === version)
  let open = $derived(now && mission.status === 'awaiting_approval')
  let tasks = $derived(mission ? store.tasks(mission.id) : [])
  let busy = $state(false)

  let allowed = $derived.by(() => {
    if (!mission) return []
    const g = mission.grants
    const out = []
    const places = g.projects.filter((p) => p !== mission.project).map((p) => store.project[p]?.name).filter(Boolean)
    if (places.length) out.push(['folder', `Làm cả trong ${places.join(', ')}`])
    for (const r of g.reach) out.push([r.write ? 'edit' : 'eye', r.write ? `Thay đổi trực tiếp trong ${r.path}` : `Đọc ${r.path}`, r.write])
    if (g.mcps.length) out.push(['link', `Dùng kết nối ${g.mcps.join(', ')}`])
    if (g.plugins.length) out.push(['box', `Dùng gói ${g.plugins.join(', ')}`])
    if (g.unchecked) out.push(['eye', 'Giao kết quả mà không có người soát lại', true])
    return out
  })
  async function decide(action, args) {
    busy = true
    await act(action, { id: mission.id, version, ...args })
    busy = false
  }
</script>

<article class="card" class:open class:brief>
  <button class="head" disabled={!mission} onclick={() => store.openMission(mission.id)}><small>{brief ? 'Kế hoạch này được không?' : open ? 'Kế hoạch chờ bạn duyệt' : `Kế hoạch${version > 1 ? `, bản ${version}` : ''}`}</small><b>{brief ? tasks.length > 1 ? `${tasks.length} việc, làm theo thứ tự trong sơ đồ` : 'Một việc' : title}</b></button>
  {#if !mission}<p class="dim">Kế hoạch này không còn nữa.</p>
  {:else if !now}<p class="dim">Đã có bản mới hơn.</p>
  {:else if open}
    {#if !brief}<ol>
      {#each tasks as t (t.id)}
        <li><button onclick={() => (store.openMission(mission.id), (store.view.task = t.id))}>
          <Avatar role={t.role} size={30} /><span class="grow"><span>{t.title}</span><small>{store.role(t.role)?.title ?? t.role}</small></span>
        </button></li>
      {/each}
    </ol>{/if}
    {#if allowed.length}<div class="allow"><b>Khi bạn đồng ý, đội được phép:</b>{#each allowed as [icon, text, big]}<p class:big><Icon name={icon} size={17} />{text}</p>{/each}</div>{/if}
    <div class="acts">
      <button class="btn main" disabled={busy} onclick={() => decide('mission.approve')}><Icon name="check" size={18} />Đồng ý, bắt đầu</button>
      <button class="btn" onclick={() => (store.view.revise = `${mission.id}:${mission.plan_version}`)}>Muốn đổi</button>
      <button class="btn quiet" disabled={busy} onclick={() => decide('mission.reject', { text: '' })}>Bỏ</button>
    </div>
  {:else}<p class="dim">{tasks.length} việc · {mission.status === 'rejected' ? 'bạn đã bỏ' : 'bạn đã đồng ý'}</p>{/if}
</article>

<style>
  .card { padding: 1rem 1.1rem; display: grid; gap: 0.8rem; min-width: 0; animation: rise 0.35s var(--ease) backwards; }
  .open { border-color: var(--you); background: var(--you-soft); }
  b { font-weight: 600; }
  .head { display: grid; overflow-wrap: anywhere; }
  small { display: block; color: var(--dim); font-size: 0.86rem; }
  .open .head small { color: var(--you-text); font-weight: 600; }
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
