<script>
  import Icon from './Icon.svelte'
  import { clock, count, harness, left, size, windowName } from './lib.js'
  import { act, store } from './store.svelte.js'

  let pieces = $derived(store.setup?.pieces ?? [])
  let clis = $derived(pieces.filter((p) => p.kind === 'cli').sort((a, b) => (b.state !== 'missing') - (a.state !== 'missing')))
  let tools = $derived(pieces.filter((p) => p.kind !== 'cli'))
  let off = $derived(Object.values(store.harness).filter((h) => h.status === 'disabled'))
  let checking = $state(false)
  const working = (p) => ['wait', 'download', 'install'].includes(p.progress?.stage)
  const say = (g) => (g.stage === 'download' && g.total ? `Đang tải ${Math.round((100 * g.done) / g.total)}% của ${size(g.total)}` : { wait: 'Đang chờ đến lượt', download: 'Đang tải', install: 'Đang cài' }[g.stage])
  const install = (n) => act('setup.install', { names: [n] })
  async function check() {
    checking = true
    await act('cli.check')
    await store.look()
    checking = false
  }
  const tone = (n) => (n > 40 ? 'var(--ok)' : n > 12 ? 'var(--you)' : 'var(--bad)')
  const set = (n, k, v) => act('settings.set', { key: `harness.${n}.${k}`, value: v })
</script>

<div class="page"><div>
  <div class="row name"><h1 class="grow">Tài khoản AI</h1><button class="btn" disabled={checking} onclick={check}><Icon name="refresh" size={17} />{checking ? 'Đang kiểm tra…' : 'Kiểm tra ngay'}</button></div>
  <p class="lead">Đội dùng chính các tài khoản này để làm việc. Khi một tài khoản hết lượt, việc đang dở được giao cho người cùng vai trò ở tài khoản khác. Bạn đăng nhập trong chương trình của từng hãng, Rolica không thấy mật khẩu.</p>

  {#each clis as p (p.name)}
    {@const h = store.harness[p.name]}
    {@const x = harness(p.name)}
    {@const used = store.meta.tokens?.[p.name]}
    <section class="card" class:gone={p.state === 'missing'}>
      <div class="top">
        <span class="mark" style:--c={x.color}>{x.mark}</span>
        <div class="grow"><h2>{x.name}</h2>
          <small>
            {#if working(p)}{say(p.progress)}
            {:else if p.progress?.stage === 'failed'}<span style:color="var(--bad)">Chưa cài được: {p.progress.error}</span>
            {:else if p.state === 'missing'}{p.about}
            {:else}Bản {p.version}{p.origin === 'official' ? `, đúng bản chính chủ của ${p.from}` : p.origin === 'checking' ? ', đang kiểm tra nguồn gốc' : ''}{/if}
          </small></div>
        {#if working(p)}<i class="spin"></i>
        {:else if p.state === 'missing'}<button class="btn main" onclick={() => install(p.name)}>Cài đặt</button>
        {:else if p.state === 'login'}<button class="btn main" onclick={() => act('setup.login', { name: p.name })}><Icon name="key" size={17} />Đăng nhập</button>
        {:else if p.state === 'blocked'}<button class="btn main" onclick={() => install(p.name)}>Cài bản chính chủ</button>
        {:else if h?.status === 'limited'}<span class="state you">Tạm hết lượt</span>
        {:else}<span class="state ok"><Icon name="check" size={18} />{h?.on_request ? 'Để dành' : 'Sẵn sàng'}</span>{/if}
      </div>
      {#if p.state === 'blocked' || (p.state === 'login' && p.name === 'agy')}<p class="say">{p.detail}</p>{/if}
      {#if h?.status === 'limited'}<div class="say row"><span class="grow">{h.until ? `Dùng lại được từ ${clock(h.until)}.` : ''}{#if h.detail}<details><summary>Hãng trả lời gì</summary><small>{h.detail}</small></details>{/if}</span><button class="btn small" onclick={() => act('cli.retry', { name: p.name })}>Thử lại ngay</button></div>{/if}
      {#if h && p.state !== 'missing'}
        {#if h.windows.length}
          <div class="wins">
            {#each h.windows as w}
              {@const n = left(w)}
              <div><span class="row"><b class="grow">{windowName(w.name)}</b><span class="num">còn <b>{n}%</b></span></span><i class="bar"><u style:width="{n}%" style:background={tone(n)}></u></i>{#if w.resets}<small>đầy lại lúc {clock(w.resets)}</small>{/if}</div>
            {/each}
          </div>
        {:else if p.state === 'ready'}<p class="small dim">Hãng này không cho biết số lượt còn lại. Rolica sẽ tự nhận ra khi hết.</p>{/if}
        <details class="more">
          <summary>{used?.week ? `Đội đã dùng ${count(used.week)} token trong 7 ngày` : 'Chi tiết'}</summary>
          <div class="opts">
            {#if used}<p class="small soft">5 giờ qua {count(used.five_hours)}, hôm nay {count(used.day)}, 7 ngày {count(used.week)} token trong {used.runs} lượt làm việc.</p>{/if}
            {#if h.measured}<p class="small dim">Hỏi hãng lần cuối lúc {clock(h.measured)}</p>{/if}
            <label class="f">Mô hình AI mặc định<select class="field" value={store.setting(`harness.${p.name}.model`) ?? ''} onchange={(e) => set(p.name, 'model', e.target.value)}><option value="">Theo mặc định của hãng</option>{#each h.models as m}<option>{m}</option>{/each}{#if store.setting(`harness.${p.name}.model`) && !h.models.includes(store.setting(`harness.${p.name}.model`))}<option>{store.setting(`harness.${p.name}.model`)}</option>{/if}</select></label>
            <label class="switch"><input type="checkbox" checked={store.setting(`harness.${p.name}.on_request`)} onchange={(e) => set(p.name, 'on_request', e.target.checked)} /><span>Để dành tài khoản này<br /><small class="hint">Chỉ dùng cho việc ghi rõ tên {x.name} trong kế hoạch, không tự lấy để làm thay tài khoản khác. Hợp với tài khoản có ít lượt.</small></span></label>
            <label class="f">Số người cùng dùng một lúc<input class="field" type="number" min="1" max="32" value={store.setting(`harness.${p.name}.max_parallel`)} onchange={(e) => +e.target.value && set(p.name, 'max_parallel', +e.target.value)} /></label>
            <div class="row wrap"><button class="btn small" onclick={() => install(p.name)}><Icon name="refresh" size={16} />Cập nhật bản mới</button><button class="btn small quiet" onclick={() => act('setup.login', { name: p.name })}>Đổi tài khoản</button><button class="btn small quiet" onclick={() => set(p.name, 'enabled', false)}>Tạm không dùng</button></div>
          </div>
        </details>
      {/if}
    </section>
  {/each}
  {#each off as h (h.name)}<section class="card top gone"><span class="mark" style:--c={harness(h.name).color}>{harness(h.name).mark}</span><h2 class="grow">{harness(h.name).name}</h2><button class="btn" onclick={() => set(h.name, 'enabled', true)}>Dùng lại</button></section>{/each}

  <h2 class="sec">Thứ khác Rolica cần trên máy</h2>
  <div class="card list">
    {#each tools as p (p.name)}
      <div class="top"><span class="grow"><b>{p.title}</b><small>{working(p) ? say(p.progress) : p.progress?.stage === 'failed' ? p.progress.error : p.about}</small></span>
        {#if working(p)}<i class="spin"></i>{:else if p.state === 'missing'}<button class="btn small {p.name === 'git' ? 'main' : ''}" onclick={() => install(p.name)}>Cài đặt</button>{:else}<span class="state ok"><Icon name="check" size={17} />{p.version}</span>{/if}</div>
    {/each}
  </div>
</div></div>

<style>
  .lead { color: var(--soft); max-width: 46rem; margin: 0.4rem 0 1.5rem; }
  section { padding: 1.1rem 1.3rem; margin-bottom: 0.8rem; display: grid; gap: 0.9rem; }
  section.gone { background: none; }
  .top { display: flex; align-items: center; gap: 1rem; }
  section.top { display: flex; }
  .page h2 { margin: 0; font-size: 1.12rem; }
  .page h2.sec { margin: 2.2rem 0 0.7rem; }
  .mark { width: 2.8rem; height: 2.8rem; border-radius: 0.85rem; display: grid; place-items: center; font-weight: 700; font-size: 1.2rem; color: var(--c); background: color-mix(in srgb, var(--c) 14%, transparent); flex: none; }
  small { display: block; color: var(--dim); font-size: 0.89rem; overflow-wrap: anywhere; }
  b { font-weight: 600; }
  .state { display: flex; align-items: center; gap: 0.45rem; font-weight: 600; font-size: 0.95rem; flex: none; }
  .ok { color: var(--ok); }
  .you { color: var(--you-text); }
  .say { background: var(--you-soft); padding: 0.7rem 0.95rem; border-radius: 0.7rem; font-size: 0.95rem; }
  .wins { display: grid; grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr)); gap: 0.9rem 1.6rem; }
  .bar { display: block; height: 0.6rem; border-radius: 0.4rem; background: var(--lift); overflow: hidden; margin: 0.35rem 0 0.25rem; }
  .bar u { display: block; height: 100%; border-radius: inherit; transition: width 0.7s var(--ease); }
  summary { padding: 0.4rem 0; cursor: pointer; color: var(--soft); font-size: 0.93rem; }
  .opts { display: grid; grid-template-columns: 1fr 1fr; gap: 0.9rem; padding-top: 0.9rem; align-items: end; }
  .opts > p, .opts > .row { grid-column: 1 / 3; }
  .list { padding: 0.3rem 1.3rem; }
  .list .top { padding: 0.75rem 0; border-top: 1px solid var(--line); }
  .list .top:first-child { border-top: 0; }
  .spin { width: 1.5rem; height: 1.5rem; border-radius: 50%; border: 3px solid var(--run-soft); border-top-color: var(--run); animation: turn 0.9s linear infinite; }
  @keyframes turn { to { transform: rotate(1turn); } }
  @media (max-width: 640px) { .name { flex-wrap: wrap; } .name h1 { flex-basis: 12rem; } .opts { grid-template-columns: 1fr; } .opts > * { grid-column: 1 !important; } }
</style>
