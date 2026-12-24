<script>
  import { untrack } from 'svelte'
  import Modal from './Modal.svelte'
  import { ACCESS, KIND, harness } from './lib.js'
  import { act, get, store } from './store.svelte.js'

  let { role, onclose } = $props()
  const PARTS = [['Mission', 'Người này lo việc gì?', 'Kết quả mà họ chịu trách nhiệm, trong một hai câu'], ['Method', 'Họ làm như thế nào?', 'Các bước, theo thứ tự'], ['Quality bar', 'Thế nào là làm tốt?', 'Những điều phải đúng khi xong việc'], ['Limits', 'Họ không được làm gì?', 'Những việc nằm ngoài phần của họ']]
  const r = untrack(() => role)
  const fresh = !r.name
  /** The description is four known sections; anything else in it is kept with the one before. */
  const cut = (body) => {
    const out = Object.fromEntries(PARTS.map(([k]) => [k, '']))
    let at = ''
    for (const l of (body ?? '').split('\n')) {
      const h = l.match(/^## (.*)$/)?.[1].trim()
      if (h && h in out) at = h
      else if (at) out[at] += `${l}\n`
    }
    for (const k in out) out[k] = out[k].trim()
    return out
  }
  let title = $state(r.title ?? '')
  let description = $state(r.description ?? '')
  let access = $state(r.access ?? 'write')
  let gate = $state(r.gate ?? false)
  let parts = $state(cut(r.body))
  let harnesses = $state([...(r.harnesses ?? [])])
  let models = $state({ ...r.models })
  let effort = $state(r.effort ?? '')
  let tools = $state((r.tools ?? []).join('\n'))
  let deny = $state((r.deny ?? []).join('\n'))
  let paths = $state((r.paths ?? []).join('\n'))
  let has = $state({ skill: [...(r.skills ?? [])], mcp: [...(r.mcps ?? [])], plugin: [...(r.plugins ?? [])] })
  let kit = $state.raw([])
  let busy = $state(false)
  get('store.list').then((s) => (kit = s.items), () => {})
  let clis = $derived(Object.keys(store.harness))

  const name = () => r.name ?? (title.normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/đ/gi, 'd').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40) || 'vai-tro')
  const lines = (s) => s.split('\n').map((x) => x.trim()).filter(Boolean)
  const flip = (list, x) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x])
  async function save(e) {
    e.preventDefault()
    if (fresh && store.role(name())) return store.toast(`Đã có người tên “${store.role(name()).title}”. Hãy đặt tên khác.`)
    busy = true
    const ok = await act('role.save', {
      name: name(), title, description, access, gate: gate && access !== 'write', effort, harnesses,
      body: PARTS.map(([k]) => `## ${k}\n${parts[k].trim() || '-'}`).join('\n\n'),
      models: Object.entries(models).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`),
      skills: has.skill, mcps: has.mcp, plugins: has.plugin, tools: lines(tools), deny: lines(deny), paths: lines(paths),
    })
    busy = false
    if (ok) {
      store.toast(fresh ? `${title} đã vào đội.` : 'Đã lưu.', false)
      onclose()
    }
  }
</script>

<Modal title={fresh ? 'Thêm người vào đội' : `Sửa ${r.title}`} {onclose} width="48rem">
  <form class="stack" onsubmit={save}>
    <label class="f">Gọi là gì?<input class="field" bind:value={title} required placeholder="Ví dụ: Người soạn giáo án" /></label>
    <label class="f">Khi nào nên giao việc cho người này, khi nào không?<small>Trưởng nhóm dựa vào câu này để chọn người.</small><textarea class="field" rows="2" minlength="40" required bind:value={description}></textarea></label>
    <fieldset>
      <legend>Được phép làm gì?</legend>
      <div class="three">{#each Object.entries(ACCESS) as [k, [n, about]]}<label class="card" class:on={access === k}><input type="radio" name="access" value={k} bind:group={access} /><b>{n}</b><small>{about}</small></label>{/each}</div>
      {#if access !== 'write'}<label class="switch"><input type="checkbox" bind:checked={gate} /><span>Kiểm tra việc của người khác và được yêu cầu làm lại</span></label>{/if}
    </fieldset>
    {#each PARTS as [k, q, hint]}<label class="f">{q}<textarea class="field" rows={k === 'Method' ? 5 : 3} bind:value={parts[k]} placeholder={hint}></textarea></label>{/each}

    {#if kit.length}
      <fieldset>
        <legend>Được trang bị</legend>
        {#each Object.entries(KIND) as [k, [n]]}
          {@const all = kit.filter((i) => i.what === k)}
          {#if all.length}<div class="chips"><span class="dim">{n}</span>{#each all as i (i.name)}<button type="button" class="btn small" class:on={has[k].includes(i.name)} aria-pressed={has[k].includes(i.name)} title={i.about} onclick={() => (has[k] = flip(has[k], i.name))}>{i.title || i.name}</button>{/each}</div>{/if}
        {/each}
      </fieldset>
    {/if}
    <details>
      <summary>Tuỳ chọn thêm</summary>
      <div class="stack more">
        <div class="f"><b>Ưu tiên dùng AI nào?</b><small class="hint">Bấm theo thứ tự ưu tiên. Không chọn thì tự động. Khi hết lượt, AI khác sẽ làm thay.</small>
          <div class="chips">{#each clis as c}<button type="button" class="btn small" class:on={harnesses.includes(c)} onclick={() => (harnesses = flip(harnesses, c))}>{harnesses.includes(c) ? `${harnesses.indexOf(c) + 1}. ` : ''}{harness(c).name}</button>{/each}</div></div>
        <div class="two">
          {#each clis.filter((c) => store.harness[c].models.length) as c}
            <label class="f">Mô hình AI của {harness(c).name}<select class="field" bind:value={models[c]}><option value={undefined}>Mặc định</option>{#each store.harness[c].models as m}<option>{m}</option>{/each}{#if models[c] && !store.harness[c].models.includes(models[c])}<option>{models[c]}</option>{/if}</select></label>
          {/each}
          <label class="f">Suy nghĩ kỹ đến đâu<select class="field" bind:value={effort}><option value="">Mặc định</option><option value="low">Nhanh</option><option value="medium">Vừa</option><option value="high">Rất kỹ</option></select></label>
        </div>
        <label class="f">Chỉ được dùng các công cụ này<small>Mỗi dòng một công cụ, ví dụ shell(git *), edit(docs/*), web, mcp:github/get_*. Để trống là mọi thứ mà quyền cho phép.</small><textarea class="field mono" rows="2" bind:value={tools}></textarea></label>
        <label class="f">Không bao giờ được dùng<textarea class="field mono" rows="2" bind:value={deny}></textarea></label>
        <label class="f">Chỉ được sửa trong các đường dẫn này<textarea class="field mono" rows="2" bind:value={paths}></textarea></label>
      </div>
    </details>
    <div class="row"><button class="btn main big" disabled={busy}>{fresh ? 'Thêm vào đội' : 'Lưu thành bản mới'}</button><button type="button" class="btn quiet" onclick={onclose}>Thôi</button></div>
  </form>
</Modal>

<style>
  fieldset { border: 0; padding: 0; margin: 0; display: grid; gap: 0.7rem; min-width: 0; }
  legend { font-weight: 600; font-size: 0.94rem; margin-bottom: 0.4rem; padding: 0; }
  .three { display: grid; grid-template-columns: repeat(3, 1fr); gap: 0.6rem; }
  .three label { padding: 0.8rem 0.9rem; cursor: pointer; display: grid; gap: 0.15rem; align-content: start; }
  .three input { position: absolute; opacity: 0; }
  .three .on { border-color: var(--you); background: var(--you-soft); }
  .three label:focus-within { outline: 3px solid color-mix(in srgb, var(--you) 60%, transparent); }
  b { font-weight: 600; }
  small { color: var(--dim); font-size: 0.87rem; line-height: 1.4; }
  .chips { display: flex; flex-wrap: wrap; gap: 0.4rem; align-items: center; }
  .chips .on { background: var(--you-soft); border-color: var(--you); }
  summary { cursor: pointer; font-weight: 600; }
  .more { padding-top: 0.9rem; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0.8rem; }
  @media (max-width: 640px) { .three, .two { grid-template-columns: 1fr; } }
</style>
