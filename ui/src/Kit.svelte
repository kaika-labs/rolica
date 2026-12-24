<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Needs from './Needs.svelte'
  import Sure from './Sure.svelte'
  import Tool from './Tool.svelte'
  import { KIND } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let kit = $state.raw({ items: [], errors: [], signed_in: [], used_by: {} })
  let words = $state('')
  let list = $state.raw([])
  let title = $state('Rolica gợi ý')
  let busy = $state('')
  let found = $state.raw(null)
  let taking = $state([])
  let values = $state({})
  let picked = $state('')
  let writing = $state(false)
  let skill = $state({ name: '', about: '', body: '' })
  let item = $derived(kit.items.find((i) => `${i.what}:${i.name}` === picked))

  const load = () => get('store.list').then((r) => (kit = r), (e) => store.toast(e.message))
  $effect(() => {
    store.roles
    load()
  })
  let turn = 0
  async function search(w) {
    const me = ++turn
    busy = 'search'
    const r = await act('store.search', { words: w })
    if (me !== turn) return
    busy = ''
    if (!r) return
    list = r.list
    title = w ? (r.list.length ? 'Tìm thấy' : 'Không tìm thấy gì. Thử một từ khác, tiếng Anh thường cho nhiều kết quả hơn.') : 'Rolica gợi ý'
    if (r.errors.length) store.toast(r.errors.join(' '))
  }
  $effect(() => {
    search('')
  })
  /** An address rather than words to look for. */
  const place = (s) => /^(https?:\/\/|npm:|pypi:|git@|[~./]|[A-Za-z]:\\|\{)/.test(s) || /^[\w.-]+\/[\w./@#-]+$/.test(s)
  async function look(source) {
    busy = source
    const f = await act('store.look', { source })
    busy = ''
    if (!f) return
    if (!f.offers.length) {
      list = f.list
      title = `Có trong ${f.source}`
      return
    }
    found = f
    values = {}
    taking = f.offers.length > 12 ? [] : f.offers.map((o) => `${o.what}:${o.name}`)
  }
  function go(e) {
    e.preventDefault()
    const w = words.trim()
    if (place(w)) look(w)
    else search(w)
  }
  const pairs = (v) => Object.entries(v).filter(([, x]) => x).map(([k, x]) => `${k}=${x}`)
  async function add() {
    busy = 'add'
    const had = found.offers.some((o) => taking.includes(`${o.what}:${o.name}`) && kit.items.some((i) => i.what === o.what && i.name === o.name))
    const r = await act('store.add', { source: found.id, names: taking, values: pairs(values), replace: had })
    busy = ''
    if (!r) return
    found = null
    await load()
    store.toast('Đã cài. Bạn hoặc trưởng nhóm có thể trao nó cho các vai trò.', false)
  }
  async function update() {
    busy = 'update'
    const r = await act('store.update', {})
    busy = ''
    if (!r) return
    const bad = r.filter((x) => x.error)
    if (bad.length) store.toast(bad.map((x) => `${x.name}: ${x.error}`).join('; '))
    else store.toast(r.some((x) => x.updated) ? `Đã cập nhật ${r.filter((x) => x.updated).map((x) => x.name).join(', ')}.` : 'Mọi thứ đang ở bản mới nhất.', false)
    load()
  }
  async function write(e) {
    e.preventDefault()
    if (await act('skill.save', skill)) {
      writing = false
      skill = { name: '', about: '', body: '' }
      load()
    }
  }
  const have = (l) => kit.items.some((i) => i.origin?.source && i.origin.source === l.source)
</script>

<div class="page"><div>
  <h1>Kho công cụ</h1>
  <p>Trang bị thêm cho đội: kết nối với ứng dụng bạn dùng, kỹ năng mới, gói mở rộng. Cài một lần, người nào trong đội cần thì được trao.</p>

  <form class="find" onsubmit={go}>
    <Icon name="search" size={21} />
    <input bind:value={words} placeholder="Bạn muốn đội làm được gì? Ví dụ: excel, notion, trình duyệt" aria-label="Tìm trong kho" oninput={() => !words && search('')} />
    <button class="btn main" disabled={!!busy}>{busy ? 'Đang tìm…' : place(words.trim()) ? 'Xem' : 'Tìm'}</button>
  </form>
  <p class="hint">Cũng dán được địa chỉ GitHub, trang web, thư mục trên máy, <code>npm:gói</code>, <code>pypi:gói</code> hoặc cấu hình MCP.</p>

  {#if kit.items.length || kit.errors.length}
    <div class="row h"><h2 class="grow">Đã có trong kho</h2><button class="btn small quiet" onclick={() => (writing = true)}><Icon name="plus" size={16} />Viết kỹ năng</button><button class="btn small quiet" disabled={busy === 'update'} onclick={update}><Icon name="refresh" size={16} />{busy === 'update' ? 'Đang cập nhật…' : 'Cập nhật tất cả'}</button></div>
    {#each kit.errors as e}<p class="bad"><Icon name="warn" size={18} />{e}</p>{/each}
    <div class="grid">
      {#each kit.items as i (`${i.what}:${i.name}`)}
        <button class="card it" onclick={() => (picked = `${i.what}:${i.name}`)}>
          <span class="ic"><Icon name={KIND[i.what][2]} size={22} /></span>
          <span class="grow"><b class="cut">{i.title || i.name}</b><small class="two">{i.about || KIND[i.what][0]}</small>
            {#if i.missing.length}<small class="you">Cần thêm khoá để dùng</small>{:else}<small>{KIND[i.what][0]}{kit.used_by[`${i.what}:${i.name}`] ? `, ${kit.used_by[`${i.what}:${i.name}`].length} người đang dùng` : ''}</small>{/if}</span>
        </button>
      {/each}
    </div>
  {/if}

  <div class="row h"><h2 class="grow">{title}</h2>{#if !kit.items.length}<button class="btn small quiet" onclick={() => (writing = true)}><Icon name="plus" size={16} />Viết kỹ năng</button>{/if}</div>
  <div class="list card" class:busy={busy === 'search'}>
    {#each list as l (l.source + l.name)}
      <div class="line">
        <span class="ic"><Icon name={KIND[l.what]?.[2] ?? 'box'} size={20} /></span>
        <span class="grow"><b>{l.name}</b><small class="two">{l.about}</small><small class="cut">{KIND[l.what]?.[0] ?? 'Bộ sưu tập'}{l.from ? ` · ${l.from}` : ''}</small></span>
        {#if have(l)}<span class="ok"><Icon name="check" size={18} />Đã cài</span>{:else}<button class="btn small" disabled={!!busy} onclick={() => look(l.source)}>{busy === l.source ? 'Đang mở…' : 'Xem và cài'}</button>{/if}
      </div>
    {:else}<p class="dim pad">{busy ? 'Đang tìm…' : 'Chưa có gì ở đây.'}</p>{/each}
  </div>
</div></div>

{#if found}
  <Modal title="Cài vào kho?" onclose={() => (found = null)} width="42rem">
    <p class="hint">{found.source.startsWith('{') ? 'Từ cấu hình MCP' : `Nguồn: ${found.source}`}{found.version ? `, bản ${found.version.slice(0, 12)}` : ''}</p>
    {#each found.offers as o (`${o.what}:${o.name}`)}
      {@const id = `${o.what}:${o.name}`}
      <div class="card offer">
        <label class="row"><input type="checkbox" checked={taking.includes(id)} onchange={() => (taking = taking.includes(id) ? taking.filter((x) => x !== id) : [...taking, id])} /><Icon name={KIND[o.what][2]} size={20} /><b class="grow">{o.name}</b><small>{KIND[o.what][0]}</small></label>
        {#if o.about}<p class="soft">{o.about}</p>{/if}
        {#if o.holds.length}<p class="small dim">Gồm: {o.holds.join(', ')}</p>{/if}
        {#if o.runs.length}<details><summary>Nó sẽ chạy hoặc kết nối tới</summary>{#each o.runs as r}<code>{r}</code>{/each}</details>{/if}
        {#if taking.includes(id) && o.needs.length}<Needs needs={o.needs} bind:values /><p class="hint">Khoá được giữ trên máy này và chỉ đưa cho công cụ đó. Có thể để trống và điền sau.</p>{/if}
      </div>
    {/each}
    <p class="hint"><Icon name="warn" size={15} /> Chỉ cài thứ đến từ nơi bạn tin. Nó chạy trong giới hạn an toàn của Rolica, nhưng vẫn thấy được những gì đội gửi cho nó.</p>
    <div class="row"><button class="btn main big" disabled={!taking.length || busy === 'add'} onclick={add}>{busy === 'add' ? 'Đang cài…' : `Cài${taking.length > 1 ? ` ${taking.length} thứ` : ''}`}</button><button class="btn quiet" onclick={() => (found = null)}>Thôi</button></div>
  </Modal>
{/if}
{#if item}<Tool {item} used={kit.used_by[picked] ?? []} signed={kit.signed_in.includes(item.name)} onchange={load} onclose={() => (picked = '')} />{/if}
{#if writing}
  <Modal title="Viết một kỹ năng" onclose={() => (writing = false)} width="42rem">
    <p class="soft">Kỹ năng là cách làm của riêng bạn, viết ra một lần để cả đội làm theo. Ví dụ: cách trình bày báo giá của công ty.</p>
    <form class="stack" onsubmit={write}>
      <label class="f">Tên ngắn<small>Chữ thường không dấu, nối bằng gạch ngang</small><input class="field" bind:value={skill.name} pattern="[a-z0-9][a-z0-9-]+" required placeholder="bao-gia" /></label>
      <label class="f">Dùng khi nào?<input class="field" bind:value={skill.about} minlength="20" required placeholder="Khi soạn báo giá gửi khách hàng" /></label>
      <label class="f">Cách làm<textarea class="field" rows="10" bind:value={skill.body} minlength="50" required placeholder="Viết từng bước, như dặn một người mới vào làm"></textarea></label>
      <button class="btn main big">Cất vào kho</button>
    </form>
  </Modal>
{/if}

<style>
  .find { display: flex; align-items: center; gap: 0.8rem; margin: 1.5rem 0 0.5rem; background: var(--panel); border: 1.5px solid var(--line2); border-radius: 1.1rem; padding: 0.4rem 0.45rem 0.4rem 1.1rem; color: var(--dim); }
  .find:focus-within { border-color: var(--you); }
  .find input { flex: 1; min-width: 0; border: 0; outline: none; background: none; font-size: 1.05rem; color: var(--text); min-height: 2.6rem; }
  .h { margin-top: 2rem; }
  .page .h h2 { margin: 0; }
  @media (max-width: 640px) { .h { flex-wrap: wrap; } .page .h h2 { flex-basis: 100%; } .line { flex-wrap: wrap; } .line .grow { flex-basis: calc(100% - 4rem); } }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(18rem, 100%), 1fr)); gap: 0.7rem; margin-top: 0.7rem; }
  .it { display: flex; gap: 0.9rem; padding: 0.95rem 1rem; align-items: start; transition: border-color 0.15s; min-width: 0; }
  .it:hover { border-color: var(--line2); }
  .ic { width: 2.6rem; height: 2.6rem; border-radius: 0.8rem; background: var(--raise); color: var(--soft); display: grid; place-items: center; flex: none; }
  b { font-weight: 600; display: block; }
  small { display: block; color: var(--dim); font-size: 0.87rem; line-height: 1.45; }
  .two { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; color: var(--soft); }
  .you { color: var(--you-text); font-weight: 600; }
  .list { margin-top: 0.7rem; padding: 0.3rem 1.1rem; transition: opacity 0.2s; }
  .list.busy { opacity: 0.55; }
  .line { display: flex; align-items: center; gap: 1rem; padding: 0.85rem 0; border-top: 1px solid var(--line); }
  .line:first-child { border-top: 0; }
  .ok { display: flex; align-items: center; gap: 0.4rem; color: var(--ok); font-weight: 500; font-size: 0.92rem; }
  .bad { display: flex; gap: 0.6rem; color: var(--bad); margin-top: 0.7rem; }
  .pad { padding: 1rem 0; }
  .offer { padding: 0.9rem 1.1rem; display: grid; gap: 0.6rem; overflow-wrap: anywhere; }
  .offer input[type='checkbox'] { width: 1.2rem; height: 1.2rem; accent-color: var(--you); }
  .offer label.row { cursor: pointer; }
  details code { display: block; font-size: 0.82rem; color: var(--soft); margin-top: 0.3rem; }
  summary { cursor: pointer; font-size: 0.92rem; color: var(--soft); }
  .hint :global(svg) { display: inline-block; vertical-align: -0.15rem; }
</style>
