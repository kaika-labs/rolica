<script>
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import Modal from './Modal.svelte'
  import Sure from './Sure.svelte'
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
    if (await act('project.edit', { project: project.id, name, checks: lines(checks), setup: lines(setup), links: lines(links) })) store.toast('Đã lưu.', false)
  }
  async function hide() {
    if (await act('project.edit', { project: project.id, archived: true })) {
      onclose()
      store.go('home')
      store.view.project = 'desk'
    }
  }
</script>

<Modal title={desk ? 'Đội ghi nhớ gì từ việc chung' : project.name} {onclose} width="44rem">
  {#if !desk}
    <p class="hint">{project.path}{project.kind === 'git' ? `, nhánh ${project.base_branch}` : ''}</p>
    <form class="stack" onsubmit={save}>
      <label class="f">Tên<input class="field" bind:value={name} /></label>
      <details open={project.kind === 'git' && !!(checks || setup)}>
        <summary>Dành cho dự án lập trình</summary>
        <div class="stack">
          <label class="f">Lệnh kiểm tra<small>Mỗi dòng một lệnh. Phải đạt thì công việc mới được ghép vào. Trưởng nhóm tự tìm nếu bạn để trống.</small><textarea class="field mono" rows="3" bind:value={checks}></textarea></label>
          <label class="f">Lệnh chuẩn bị<small>Chạy một lần trong mỗi bản làm việc mới, ví dụ npm ci</small><textarea class="field mono" rows="2" bind:value={setup}></textarea></label>
          <label class="f">Thư mục dùng chung<small>Thư mục ngoài Git mà đội được đọc, ví dụ node_modules</small><textarea class="field mono" rows="2" bind:value={links}></textarea></label>
        </div>
      </details>
      <div class="row"><button class="btn main">Lưu</button><Sure onsure={hide} ask="Bấm lần nữa để ẩn khỏi danh sách">Ẩn dự án này</Sure><span class="hint">Tệp của bạn vẫn còn nguyên.</span></div>
    </form>
    <h3>Đội ghi nhớ gì về dự án này</h3>
  {/if}
  {#if notes === null}<p class="dim">Đang mở…</p>
  {:else if !notes.length}<p class="soft">Chưa có gì. Sau mỗi nhiệm vụ, điều đội rút ra sẽ được kiểm chứng rồi ghi lại, để lần sau làm nhanh và đúng hơn.</p>{/if}
  {#each notes ?? [] as n (n.file)}
    <details class="card"><summary><Icon name="context-keeper" size={18} /><b class="grow">{n.title}</b>{#if n.stale.length}<small>có thể đã cũ</small>{/if}</summary><Md text={n.body} /></details>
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
