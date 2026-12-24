<script>
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Modal from './Modal.svelte'
  import Needs from './Needs.svelte'
  import Sure from './Sure.svelte'
  import { KIND, clock } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  /** One thing in the store. */
  let { item: i, used, signed, onchange, onclose } = $props()
  let values = $state({})
  let tools = $state.raw(null)
  let only = $state([])
  let trying = $state(false)
  let skill = $state.raw(null)
  let edit = $state(null)
  let write = $state('')

  $effect(() => {
    if (i.what === 'skill') get('skill.show', { name: i.name }).then((r) => (skill = r), () => {})
    only = [...i.tools]
  })
  async function save(e) {
    e.preventDefault()
    if (await act('store.set', { name: i.name, values: Object.entries(values).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`) })) {
      values = {}
      store.toast('Đã lưu.', false)
      onchange()
    }
  }
  const LIST = { mcp: 'mcps', skill: 'skills', plugin: 'plugins' }[i.what]
  async function give(name, on) {
    const had = store.role(name)?.[LIST] ?? []
    if (await act('role.save', { name, [LIST]: on ? [...had, i.name] : had.filter((x) => x !== i.name) })) onchange()
  }
  async function test() {
    trying = true
    const r = await act('store.try', { name: i.name })
    trying = false
    if (!r) return
    tools = r
    if (!only.length) only = r.map((t) => t.name)
  }
  async function tune() {
    const all = tools && only.length === tools.length
    const args = { name: i.name }
    if (tools) args.tools = all ? [] : only
    if (write.trim()) args.write = write.split('\n').map((x) => x.trim()).filter(Boolean)
    if (await act('store.tune', args)) {
      store.toast('Đã lưu giới hạn.', false)
      onchange()
    }
  }
  async function login() {
    const r = await act('store.login', { name: i.name })
    if (r) window.open(r.url, '_blank', 'noopener')
  }
  async function logout() {
    if (await act('store.logout', { name: i.name })) onchange()
  }
  async function update() {
    const r = await act('store.update', { name: i.name, what: i.what })
    if (!r) return
    if (r[0]?.error) store.toast(r[0].error)
    else store.toast(r[0]?.updated ? 'Đã cập nhật.' : 'Đang ở bản mới nhất.', false)
    onchange()
  }
  async function remove() {
    if (await act('store.remove', { name: i.name, what: i.what })) {
      onclose()
      onchange()
    }
  }
  async function keep(e) {
    e.preventDefault()
    if (await act('skill.save', edit)) {
      edit = null
      skill = await get('skill.show', { name: i.name })
      onchange()
    }
  }
  const web = $derived(i.what === 'mcp' && i.runs.some((r) => /^https?:/.test(r)))
</script>

<Modal title={i.title || i.name} {onclose} width="44rem">
  <p class="soft">{i.about}</p>
  <p class="hint">{KIND[i.what][0]} ({KIND[i.what][1]}){i.origin?.source && !i.origin.source.startsWith('{') ? ` từ ${i.origin.source}` : ''}{i.origin?.at ? `, cài ${clock(i.origin.at)}` : ''}{i.origin?.by === 'leader' ? ', do trưởng nhóm viết' : ''}</p>
  <div class="who"><Icon name="team" size={18} />
    {#each used as n (n)}<span class="chip">{store.role(n)?.title ?? n}<button aria-label="Thôi trao cho {store.role(n)?.title ?? n}" title="Thôi trao" onclick={() => give(n, false)}><Icon name="close" size={13} /></button></span>{:else}<span class="soft">Chưa ai được trao.</span>{/each}
    <select class="field" value="" aria-label="Trao cho" onchange={(e) => (give(e.target.value, true), (e.target.value = ''))}><option value="">Trao cho…</option>{#each store.roles.filter((r) => !used.includes(r.name) && r.name !== 'leader') as r}<option value={r.name}>{r.title}</option>{/each}</select>
  </div>
  {#if i.holds.length}<p class="small soft">Gồm: {i.holds.join(', ')}</p>{/if}

  {#if i.needs.length}
    <form class="stack box" onsubmit={save}><b>{i.missing.length ? 'Cần khoá để dùng được' : 'Khoá và cài đặt'}</b><Needs needs={i.needs} had={i.needs.map((n) => n.name).filter((n) => !i.missing.includes(n))} bind:values /><button class="btn {i.missing.length ? 'main' : ''}">Lưu</button></form>
  {/if}
  {#if i.what === 'mcp'}
    <div class="row wrap">
      <button class="btn" disabled={trying || i.missing.length} onclick={test}><Icon name="play" size={16} />{trying ? 'Đang thử…' : 'Dùng thử'}</button>
      {#if signed}<button class="btn" onclick={logout}>Đăng xuất</button><span class="ok"><Icon name="check" size={17} />Đã đăng nhập</span>
      {:else if web && !i.needs.length}<button class="btn" onclick={login}><Icon name="key" size={17} />Đăng nhập</button>{/if}
    </div>
    {#if tools}
      <div class="box stack"><p><b>Hoạt động tốt.</b> Nó làm được {tools.length} việc. Bỏ chọn những việc bạn không muốn đội dùng.</p>
        <div class="tools">{#each tools as t (t.name)}<label><input type="checkbox" checked={only.includes(t.name)} onchange={() => (only = only.includes(t.name) ? only.filter((x) => x !== t.name) : [...only, t.name])} /><span><code>{t.name}</code><small>{t.about}</small></span></label>{/each}</div>
      </div>
    {:else if i.tools.length}<p class="small soft">Chỉ cho dùng: <code>{i.tools.join(', ')}</code></p>{/if}
    <details><summary>Nâng cao</summary><div class="stack more">
      {#each i.runs as r}<code class="run">{r}</code>{/each}
      <label class="f">Thư mục nó được phép sửa<small>Mỗi dòng một thư mục. Bình thường nó không sửa được gì ngoài chỗ làm việc.</small><textarea class="field mono" rows="2" bind:value={write}></textarea></label>
    </div></details>
    {#if tools || write.trim()}<button class="btn main left" onclick={tune}>Lưu giới hạn</button>{/if}
  {:else if skill && !edit}
    <details open={i.origin?.by !== ''}><summary>Nội dung</summary><Md text={skill.body} /></details>
  {/if}
  {#if edit}
    <form class="stack" onsubmit={keep}><label class="f">Dùng khi nào?<input class="field" bind:value={edit.about} /></label><label class="f">Cách làm<textarea class="field mono" rows="14" bind:value={edit.body}></textarea></label><div class="row"><button class="btn main">Lưu</button><button type="button" class="btn quiet" onclick={() => (edit = null)}>Thôi</button></div></form>
  {/if}
  <div class="row wrap end">
    {#if skill?.own && !edit}<button class="btn" onclick={() => (edit = { name: i.name, about: skill.about ?? '', body: skill.body })}><Icon name="edit" size={17} />Sửa</button>{/if}
    {#if i.origin?.at && !i.origin.source.startsWith('viết')}<button class="btn quiet" onclick={update}><Icon name="refresh" size={17} />Cập nhật</button>{/if}
    <Sure onsure={remove} ask="Bấm lần nữa để gỡ"><Icon name="trash" size={17} />Gỡ khỏi kho</Sure>
  </div>
</Modal>

<style>
  b { font-weight: 600; }
  .who { display: flex; flex-wrap: wrap; gap: 0.5rem 0.6rem; align-items: center; }
  .who select { width: auto; min-width: 9rem; }
  .chip { display: inline-flex; align-items: center; gap: 0.3rem; background: var(--lift); border-radius: 0.6rem; padding: 0.3rem 0.35rem 0.3rem 0.75rem; font-weight: 500; font-size: 0.94rem; }
  .chip button { padding: 0.3rem; border-radius: 0.4rem; color: var(--dim); }
  .chip button:hover { color: var(--bad); }
  .box { background: var(--raise); border-radius: 0.9rem; padding: 1rem; }
  .box .btn { justify-self: start; }
  .ok { display: flex; align-items: center; gap: 0.4rem; color: var(--ok); font-weight: 500; }
  .tools { display: grid; gap: 0.5rem; max-height: 20rem; overflow-y: auto; }
  .tools label { display: flex; gap: 0.7rem; align-items: start; cursor: pointer; }
  .tools input { width: 1.1rem; height: 1.1rem; margin-top: 0.25rem; accent-color: var(--run); flex: none; }
  small { display: block; color: var(--dim); font-size: 0.87rem; line-height: 1.4; }
  summary { cursor: pointer; font-weight: 500; }
  .more { padding-top: 0.8rem; }
  .run { background: var(--bg); padding: 0.5rem 0.7rem; border-radius: 0.5rem; overflow-wrap: anywhere; }
  .left { justify-self: start; }
  .end { border-top: 1px solid var(--line); padding-top: 1rem; }
</style>
