<script>
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Modal from './Modal.svelte'
  import Role from './Role.svelte'
  import Sure from './Sure.svelte'
  import { ACCESS, count, harness, span } from './lib.js'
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
    const text = `Hãy tạo một vai trò mới cho đội: ${wish.trim()}. Chọn quyền, kỹ năng và kết nối phù hợp, rồi cho tôi biết vai trò đó làm được gì.`
    if (await act('chat.send', { project: 'desk', text })) {
      wish = ''
      store.openProject('desk', '')
    }
  }
  const rate = (s) => (s?.judged ? `${Math.round((100 * s.first_pass) / s.judged)}% đạt ngay lần đầu` : '')
  async function revert(r) {
    if (await act('role.revert', { name: r.name, version: r.version })) store.toast(`Đã quay lại bản ${r.version}.`, false)
    picked = ''
  }
  async function remove() {
    if (await act('role.remove', { name: role.name })) picked = ''
  }
</script>

<div class="page"><div>
  <h1>Đội ngũ</h1>
  <p>Mỗi vai trò là một người có chuyên môn riêng. Trưởng nhóm chọn người cho từng việc, tạo người mới khi cần và giúp họ làm tốt hơn sau mỗi lần.</p>
  <form class="card wish" onsubmit={ask}>
    <Avatar role="leader" size={44} />
    <input class="field" bind:value={wish} placeholder="Bạn cần thêm người làm gì? Ví dụ: người soạn giáo án tiểu học" aria-label="Người bạn cần" />
    <button class="btn main" disabled={!wish.trim()}>Nhờ tạo</button>
    <button type="button" class="btn" onclick={() => (editing = {})}>Tự viết</button>
  </form>
  {#each errors as e}<p class="bad"><Icon name="warn" size={18} />{e}</p>{/each}

  {#each [['Người do đội bạn tạo hoặc sửa', mine], ['Người có sẵn', given]] as [title, list]}
    {#if list.length}
      <h2>{title}</h2>
      <div class="grid">
        {#each list as r (r.name)}
          <button class="card one" onclick={() => open(r)}>
            <Avatar role={r.name} size={46} />
            <span class="grow"><b>{r.title}</b><small>{stats[r.name]?.done ? `${stats[r.name].done} việc${rate(stats[r.name]) ? `, ${rate(stats[r.name])}` : ''}` : r.gate ? 'Người kiểm tra' : ACCESS[r.access][0]}</small></span>
            {#if r.version > 1}<small class="ver">bản {r.version}</small>{/if}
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
    {#if role.why}<p class="why"><Icon name="skill" size={18} />{role.version > 1 ? (role.by === 'leader' ? 'Trưởng nhóm sửa lần gần nhất' : 'Lần sửa gần nhất') : 'Lý do có vai trò này'}: {role.why}</p>{/if}
    <dl>
      <dt>Quyền</dt><dd>{ACCESS[role.access][1]}{role.gate ? '. Có quyền yêu cầu làm lại' : ''}</dd>
      <dt>Dùng AI</dt><dd>{role.harnesses.map((h) => harness(h).name).join(', rồi ') || 'Tự chọn theo lượt còn lại'}{Object.keys(role.models).length ? ` (${Object.entries(role.models).map(([k, v]) => `${harness(k).name}: ${v}`).join(', ')})` : ''}</dd>
      {#if role.skills.length}<dt>Kỹ năng</dt><dd>{role.skills.join(', ')}</dd>{/if}
      {#if role.mcps.length}<dt>Kết nối</dt><dd>{role.mcps.join(', ')}</dd>{/if}
      {#if role.plugins.length}<dt>Gói mở rộng</dt><dd>{role.plugins.join(', ')}</dd>{/if}
      {#if role.tools.length}<dt>Chỉ được dùng</dt><dd><code>{role.tools.join(', ')}</code></dd>{/if}
      {#if role.deny.length}<dt>Không được dùng</dt><dd><code>{role.deny.join(', ')}</code></dd>{/if}
      {#if role.paths.length}<dt>Chỉ sửa trong</dt><dd><code>{role.paths.join(', ')}</code></dd>{/if}
      {#if s?.tasks}<dt>Đã làm</dt><dd>{s.done}/{s.tasks} việc{rate(s) ? `, ${rate(s)}` : ''}, {span(s.seconds * 1000)}{s.tokens ? `, ${count(s.tokens)} token` : ''}</dd>{/if}
    </dl>
    <details><summary>Bản mô tả công việc đầy đủ</summary><Md text={role.body} /></details>
    {#if past?.length}
      <details><summary>{past.length} bản trước</summary>
        {#each past as r (r.version)}<div class="row past"><span class="grow">Bản {r.version}{r.by === 'leader' ? ', do trưởng nhóm viết' : ''}{r.why ? `: ${r.why}` : ''}</span><button class="btn small" onclick={() => revert(r)}><Icon name="undo" size={16} />Dùng lại</button></div>{/each}
      </details>
    {/if}
    <div class="row wrap"><button class="btn main" onclick={() => ((editing = role), (picked = ''))}><Icon name="edit" size={17} />Sửa</button>{#if role.status !== 'builtin'}<Sure onsure={remove} ask="Bấm lần nữa để xoá"><Icon name="trash" size={17} />Xoá</Sure>{/if}</div>
  </Modal>
{/if}
{#if editing}<Role role={editing} onclose={() => (editing = null)} />{/if}

<style>
  .wish { display: flex; align-items: center; gap: 0.8rem; padding: 0.9rem 1.1rem; margin-top: 1.5rem; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(17.5rem, 1fr)); gap: 0.7rem; }
  .one { display: flex; align-items: center; gap: 1rem; padding: 0.9rem 1rem; transition: border-color 0.15s, transform 0.2s var(--ease); }
  .one:hover { border-color: var(--line2); transform: translateY(-1px); }
  b { display: block; font-weight: 600; line-height: 1.35; }
  small { display: block; color: var(--dim); font-size: 0.87rem; }
  .ver { align-self: start; }
  .bad { display: flex; gap: 0.6rem; color: var(--bad); margin-top: 1rem; }
  .why { display: flex; gap: 0.6rem; align-items: center; background: var(--run-soft); color: var(--run); padding: 0.6rem 0.9rem; border-radius: 0.7rem; font-size: 0.94rem; }
  dl { display: grid; grid-template-columns: 9rem 1fr; gap: 0.5rem 1rem; margin: 0; }
  dt { color: var(--dim); }
  dd { margin: 0; overflow-wrap: anywhere; }
  summary { padding: 0.4rem 0; cursor: pointer; font-weight: 500; }
  details[open] summary { margin-bottom: 0.7rem; }
  .past { padding: 0.4rem 0; border-top: 1px solid var(--line); font-size: 0.94rem; }
  @media (max-width: 720px) { .wish { flex-wrap: wrap; } dl { grid-template-columns: 1fr; gap: 0.1rem; } dd { margin-bottom: 0.6rem; } }
</style>
