<script>
  import Hooks from './Hooks.svelte'
  import Icon from './Icon.svelte'
  import Sure from './Sure.svelte'
  import { look } from './look.svelte.js'
  import { act, get, store } from './store.svelte.js'

  let rules = $state('')
  let had = $state('')
  let health = $state.raw(null)
  let busy = $state('')
  let ask = $state(window.Notification?.permission ?? 'denied')
  get('rules.show').then((r) => (rules = had = r.text), () => {})

  // The accounts have a page of their own, and `notify` a switch above.
  // Most machines can hold the team back; only where they cannot is this a question.
  const FIRST = [...(store.meta.sandboxed ? [] : ['allow_unsandboxed']), 'max_agents', 'learn_roles', 'quota_reserve_percent', 'official_only', 'home_folder']
  let main = $derived(FIRST.map((k) => store.settings.find((s) => s.key === k)).filter(Boolean))
  let rest = $derived(store.settings.filter((s) => !FIRST.includes(s.key) && s.key !== 'notify' && !s.key.startsWith('harness.')).sort((a, b) => !a.about - !b.about))
  const set = (s, v) => act('settings.set', { key: s.key, value: v }).then((r) => r?.restart && store.toast('Thay đổi này có hiệu lực khi mở lại Rolica.', false))
  const lines = (v) => v.split('\n').map((x) => x.trim()).filter(Boolean)
  async function save() {
    if (await act('rules.set', { text: rules })) {
      had = rules
      store.toast('Đã lưu. Cả đội sẽ theo từ việc tiếp theo.', false)
    }
  }
  async function doctor() {
    busy = 'doctor'
    health = (await act('doctor.run')) || null
    busy = ''
  }
  async function backup() {
    const r = await act('backup.now')
    if (r) store.toast(`Đã sao lưu vào ${r.path}`, false)
  }
  async function quit() {
    await fetch('/api/shutdown', { method: 'POST' }).catch(() => {})
    store.toast('Rolica đã tắt. Mở lại bằng biểu tượng của nó.', false)
  }
</script>

{#snippet one(s)}
  {#if typeof s.value === 'boolean'}<label class="switch"><input type="checkbox" checked={s.value} onchange={(e) => set(s, e.target.checked)} /><span>{s.about ?? s.key}</span></label>
  {:else}<label class="f line"><span>{s.about ?? s.key}</span>
    {#if typeof s.value === 'number'}<input class="field num" type="number" value={s.value} onchange={(e) => e.target.value !== '' && set(s, +e.target.value)} />
    {:else if Array.isArray(s.value)}<textarea class="field mono" rows={Math.max(2, s.value.length)} value={s.value.join('\n')} onchange={(e) => set(s, lines(e.target.value))}></textarea>
    {:else}<input class="field" value={typeof s.value === 'string' ? s.value : JSON.stringify(s.value)} onchange={(e) => set(s, e.target.value)} />{/if}</label>{/if}
{/snippet}

<div class="page"><div>
  <h1>Cài đặt</h1>

  <h2>Màn hình</h2>
  <div class="card set">
    <div class="pick"><span>Cỡ chữ</span><div role="group">{#each [['s', 'Nhỏ'], ['m', 'Vừa'], ['l', 'Lớn']] as [k, n]}<button class:on={look.size === k} aria-pressed={look.size === k} onclick={() => look.set('size', k)}>{n}</button>{/each}</div></div>
    <div class="pick"><span>Nền</span><div role="group">{#each [['auto', 'Theo máy'], ['light', 'Sáng'], ['dark', 'Tối']] as [k, n]}<button class:on={look.theme === k} aria-pressed={look.theme === k} onclick={() => look.set('theme', k)}>{n}</button>{/each}</div></div>
    <label class="switch"><input type="checkbox" checked={store.setting('notify')} onchange={async (e) => { act('settings.set', { key: 'notify', value: e.target.checked }); if (e.target.checked && ask === 'default') ask = await Notification.requestPermission() }} /><span>Báo trên màn hình khi có việc cần bạn</span></label>
  </div>

  <h2>Quy tắc chung cho cả đội</h2>
  <p class="hint">Ai cũng đọc trước khi làm. Ví dụ: luôn viết tiếng Việt, xưng hô lịch sự, tệp xong để dạng Word.</p>
  <textarea class="field rules" rows="5" bind:value={rules} aria-label="Quy tắc chung"></textarea>
  <button class="btn main" disabled={rules === had} onclick={save}>Lưu quy tắc</button>

  <h2>Cách đội làm việc</h2>
  <div class="card set">{#each main as s (s.key)}{@render one(s)}{/each}
    {#if rest.length}<details><summary>Cài đặt nâng cao</summary><div class="set in">{#each rest as s (s.key)}{@render one(s)}{/each}</div></details>{/if}
  </div>

  <Hooks />

  <h2>Máy và dữ liệu</h2>
  <div class="card set">
    <div class="row wrap">
      <button class="btn" disabled={busy === 'doctor'} onclick={doctor}><Icon name="check" size={17} />{busy === 'doctor' ? 'Đang kiểm tra…' : 'Kiểm tra máy'}</button>
      <button class="btn" onclick={backup}><Icon name="save" size={17} />Sao lưu ngay</button>
      <Sure onsure={quit} ask="Bấm lần nữa để tắt">Tắt Rolica</Sure>
    </div>
    {#if health}<ul>{#each health as h}<li><span style:color={h.ok ? 'var(--ok)' : 'var(--bad)'}><Icon name={h.ok ? 'check' : 'warn'} size={18} /></span><b>{h.name}</b><span class="soft">{h.text}</span></li>{/each}</ul>{/if}
    <p class="hint">Rolica {store.meta.version}. Mọi việc ở đây cũng làm được bằng cửa sổ dòng lệnh: gõ <code>rolica --help</code>.</p>
  </div>
</div></div>

<style>
  .set { padding: 1.1rem 1.3rem; display: grid; gap: 1.1rem; }
  .set.in { padding: 0.9rem 0 0; }
  .pick { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 1rem; font-weight: 500; }
  .pick div { display: flex; border: 1px solid var(--line2); border-radius: 0.7rem; overflow: hidden; }
  .pick button { white-space: nowrap; padding: 0.45rem clamp(0.7rem, 2vw, 1.1rem); font-weight: 500; color: var(--soft); }
  .pick .on { background: var(--you-soft); color: var(--text); font-weight: 600; }
  .line { grid-template-columns: 1fr 15rem; align-items: center; gap: 1.2rem; font-weight: 500; overflow-wrap: anywhere; }
  .rules { margin: 0.6rem 0; }
  summary { padding: 0.4rem 0; cursor: pointer; color: var(--soft); font-weight: 500; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 0.55rem; }
  li { display: grid; grid-template-columns: 1.2rem 10rem 1fr; gap: 0.8rem; align-items: start; overflow-wrap: anywhere; }
  li span:first-child { padding-top: 0.15rem; }
  b { font-weight: 600; }
  @media (max-width: 720px) { .line { grid-template-columns: 1fr; gap: 0.3rem; } li { grid-template-columns: 1.2rem 1fr; } li .soft { grid-column: 2; } }
</style>
