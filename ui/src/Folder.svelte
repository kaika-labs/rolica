<script>
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import { act, get, store } from './store.svelte.js'

  let { onclose } = $props()
  let mode = $state('new')
  let name = $state('')
  let git = $state(false)
  let at = $state.raw(null)
  let busy = $state(false)
  let error = $state('')

  async function look(path) {
    error = ''
    try {
      at = await get('files.list', path ? { path } : {})
    } catch (e) {
      error = e.message
    }
  }
  $effect(() => {
    if (mode === 'old' && !at) look()
  })
  async function done(p) {
    busy = false
    if (!p) return
    store.project = { ...store.project, [p.id]: p }
    store.openProject(p.id)
    onclose()
  }
  async function make(e) {
    e.preventDefault()
    busy = true
    done(await act('project.new', { name: name.trim(), git }))
  }
  async function add() {
    busy = true
    done(await act('project.add', { path: at.path }))
  }
  const join = (d) => (at.path.endsWith(at.sep) ? at.path + d : at.path + at.sep + d)
  const focus = (n) => n.focus()
</script>

<Modal title="Thêm dự án" {onclose} width="38rem">
  <div class="tabs" role="tablist">
    <button role="tab" aria-selected={mode === 'new'} class:on={mode === 'new'} onclick={() => (mode = 'new')}><Icon name="plus" size={18} />Tạo mới</button>
    <button role="tab" aria-selected={mode === 'old'} class:on={mode === 'old'} onclick={() => (mode = 'old')}><Icon name="folder" size={18} />Chọn thư mục có sẵn</button>
  </div>
  {#if mode === 'new'}
    <form class="stack" onsubmit={make}>
      <label class="f">Dự án tên là gì?<input class="field" bind:value={name} {@attach focus} placeholder="Ví dụ: Đám cưới, Báo cáo quý 1, Trang web cửa hàng" autocomplete="off" /></label>
      <p class="hint">Rolica tạo một thư mục cùng tên trong <b>{store.meta.new_home.replace(store.meta.home, 'Thư mục cá nhân')}</b> và để mọi kết quả ở đó.</p>
      <label class="switch"><input type="checkbox" bind:checked={git} /><span>Đây là dự án lập trình<br /><small class="hint">Quản lý bằng Git. Không rõ thì cứ để tắt.</small></span></label>
      <button class="btn main big" disabled={busy || !name.trim()}>Tạo dự án</button>
    </form>
  {:else if at}
    <div class="where">
      <button class="btn small quiet" disabled={!at.parent} onclick={() => look(at.parent)}><Icon name="up" size={16} />Lên trên</button>
      <code class="cut grow" title={at.path}>{at.path}</code>
    </div>
    <div class="list">
      {#each at.folders as d}<button onclick={() => look(join(d))}><Icon name="folder" size={19} /><span class="cut">{d}</span><Icon name="chevron" size={15} /></button>
      {:else}<p class="dim">Không có thư mục nào bên trong.</p>{/each}
    </div>
    {#if error}<p style:color="var(--bad)">{error}</p>{/if}
    <p class="hint">Đội làm việc trên bản sao. Thư mục của bạn chỉ thay đổi khi bạn nhận kết quả.{at.git ? ' Thư mục này đang dùng Git.' : ''}</p>
    <button class="btn main big" disabled={busy} onclick={add}>Dùng thư mục “{at.path.split(at.sep).filter(Boolean).at(-1) ?? at.path}”</button>
  {:else}<p class="dim">{error || 'Đang mở…'}</p>{/if}
</Modal>

<style>
  .tabs { display: grid; grid-template-columns: 1fr 1fr; gap: 0.5rem; }
  .tabs button { display: flex; gap: 0.6rem; align-items: center; justify-content: center; padding: 0.75rem; border: 1px solid var(--line2); border-radius: 0.8rem; font-weight: 600; color: var(--soft); }
  .tabs .on { border-color: var(--you); background: var(--you-soft); color: var(--text); }
  .where { display: flex; align-items: center; gap: 0.6rem; }
  .list { border: 1px solid var(--line); border-radius: 0.8rem; max-height: 19rem; overflow-y: auto; padding: 0.35rem; }
  .list button { display: flex; align-items: center; gap: 0.7rem; width: 100%; padding: 0.5rem 0.6rem; border-radius: 0.5rem; }
  .list button:hover { background: var(--raise); }
  .list .cut { flex: 1; }
  .list p { padding: 0.8rem; }
</style>
