<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Sure from './Sure.svelte'
  import { act, get, store } from './store.svelte.js'

  let hooks = $state.raw([])
  let events = $state.raw([])
  let form = $state(null)
  let does = $state('text')
  let result = $state.raw(null)
  const load = () => get('hook.list').then((r) => ((hooks = r.hooks), (events = r.events)), (e) => store.toast(e.message))
  load()
  const about = (on) => ((t) => t.charAt(0).toUpperCase() + t.slice(1))(events.find((e) => e.name === on)?.about ?? on)
  const what = (h) => (h.text ? `Nhắc: “${h.text}”` : h.url ? `Báo tới ${h.url}` : `Chạy ${h.run}`)
  function edit(h) {
    form = { on: 'mission.review', name: '', run: '', url: '', text: '', tool: '', role: '', project: '', cli: '', timeout: 30, off: false, ...h }
    does = h?.run ? 'run' : h?.url ? 'url' : h?.text ? 'text' : 'run'
    result = null
  }
  async function save(e) {
    e.preventDefault()
    const h = { ...form }
    for (const k of ['run', 'url', 'text']) if (k !== does) h[k] = ''
    if (!h.name) h.name = `${about(h.on)} (${hooks.length + 1})`
    if (await act('hook.save', h)) {
      form = null
      load()
    }
  }
  const flip = async (h) => (await act('hook.save', { ...h, off: !h.off })) && load()
  const test = async (h) => (result = { name: h.name, ...(await act('hook.test', { name: h.name })) })
  let refuse = $derived(events.find((e) => e.name === form?.on)?.may_refuse)
</script>

<div class="row h"><h2 class="grow">Việc tự động</h2><button class="btn small" onclick={() => edit()}><Icon name="plus" size={16} />Thêm</button></div>
<p class="hint">Khi một điều xảy ra, Rolica tự làm việc bạn dặn: báo cho ứng dụng khác, chạy một lệnh, hoặc nhắc người trong đội.</p>
{#if hooks.length}
  <div class="card list">
    {#each hooks as h (h.name)}
      <div class="one" class:off={h.off}>
        <Icon name="bolt" size={20} /><span class="grow"><b>{h.name}</b><small>{about(h.on)}. {what(h)}</small>
          {#if result?.name === h.name && 'code' in result}<small class="out">{result.code === 0 ? 'Chạy tốt' : result.code === 2 ? 'Từ chối' : `Lỗi ${result.code}`}{result.out || result.err ? `: ${result.out || result.err}` : ''}</small>{/if}</span>
        <button class="btn small quiet" onclick={() => test(h)}>Thử</button><button class="btn small quiet" onclick={() => edit(h)}>Sửa</button><button class="btn small quiet" onclick={() => flip(h)}>{h.off ? 'Bật' : 'Tắt'}</button>
        <Sure cls="btn small quiet danger" ask="Xoá?" onsure={async () => (await act('hook.remove', { name: h.name })) && load()}>Xoá</Sure>
      </div>
    {/each}
  </div>
{/if}

{#if form}
  <Modal title="Việc tự động" onclose={() => (form = null)} width="40rem">
    <form class="stack" onsubmit={save}>
      <label class="f">Khi nào?<select class="field" bind:value={form.on}>{#each events as e}<option value={e.name}>{about(e.name)}</option>{/each}</select></label>
      <label class="f">Thì làm gì?<select class="field" bind:value={does}><option value="run">Chạy một lệnh trên máy</option><option value="url">Báo tới một địa chỉ web</option><option value="text">Nhắc người đang làm</option></select></label>
      {#if does === 'run'}<label class="f">Lệnh<small>Lệnh nhận thông tin dạng JSON.{refuse ? ' Kết thúc bằng mã 2 nghĩa là không cho làm.' : ''}</small><textarea class="field mono" rows="2" required bind:value={form.run}></textarea></label>
      {:else if does === 'url'}<label class="f">Địa chỉ<input class="field" type="url" required bind:value={form.url} placeholder="https://" /></label>
      {:else}<label class="f">Lời nhắc<textarea class="field" rows="3" required bind:value={form.text}></textarea></label>{/if}
      <details open={!!(form.role || form.project || form.cli || form.tool)}><summary>Chỉ trong một số trường hợp</summary><div class="two">
        <label class="f">Người<select class="field" bind:value={form.role}><option value="">Ai cũng vậy</option>{#each store.roles as r}<option value={r.name}>{r.title}</option>{/each}</select></label>
        <label class="f">Dự án<select class="field" bind:value={form.project}><option value="">Ở đâu cũng vậy</option>{#each store.projects as p}<option value={p.id}>{p.kind === 'desk' ? 'Việc chung' : p.name}</option>{/each}</select></label>
        <label class="f">AI<select class="field" bind:value={form.cli}><option value="">AI nào cũng vậy</option>{#each Object.keys(store.harness) as c}<option>{c}</option>{/each}</select></label>
        {#if form.on.startsWith('tool.')}<label class="f">Công cụ<input class="field mono" bind:value={form.tool} placeholder="shell(rm *)" /></label>{/if}
        <label class="f">Chờ tối đa (giây)<input class="field" type="number" min="1" bind:value={form.timeout} /></label>
      </div></details>
      <label class="f">Tên gợi nhớ<input class="field" bind:value={form.name} placeholder="Không bắt buộc" /></label>
      <button class="btn main big">Lưu</button>
    </form>
  </Modal>
{/if}

<style>
  .h { margin-top: 2.2rem; }
  .h h2 { margin: 0 !important; }
  .list { padding: 0.3rem 1.3rem; margin-top: 0.7rem; }
  .one { display: flex; align-items: center; gap: 0.7rem; padding: 0.8rem 0; border-top: 1px solid var(--line); overflow-wrap: anywhere; }
  .one:first-child { border-top: 0; }
  .off > .grow { opacity: 0.5; }
  b { font-weight: 600; }
  small { display: block; color: var(--dim); font-size: 0.88rem; }
  .out { color: var(--run); }
  summary { cursor: pointer; font-weight: 500; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0.8rem; padding-top: 0.8rem; }
</style>
