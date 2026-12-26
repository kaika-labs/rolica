<script>
  import { tr } from './lang.svelte.js'
  let { file, comments = null, onadd = null, onremove = null } = $props()
  let open = $state('')
  let text = $state('')
  let limit = $state(1500)
  const MAX = 2000
  let total = $derived(file.hunks.reduce((n, h) => n + h.lines.length, 0))
  let hunks = $derived.by(() => {
    let left = limit
    const out = []
    for (const h of file.hunks) {
      if (left <= 0) break
      out.push({ at: h.at, lines: h.lines.slice(0, left) })
      left -= h.lines.length
    }
    return out
  })
  const lineOf = (l) => l.b ?? l.a
  function add(l) {
    if (text.trim()) onadd({ file: file.path, line: lineOf(l), side: l.t === '-' ? 'old' : 'new', text: text.trim() })
    open = ''
    text = ''
  }
  const focus = (n) => n.focus()
</script>

{#if file.binary}
  <p class="dim pad">{tr`This file is not text, so its lines cannot be compared.`}</p>
{:else if !file.hunks.length}
  <p class="dim pad">{tr`The content has not changed.`}</p>
{:else}
  <div class="diff" class:can={onadd}>
    {#each hunks as h, i}
      <div class="at">{h.at || '…'}</div>
      {#each h.lines as l, j}
        {@const id = `${i}:${j}`}
        <div class="l" class:add={l.t === '+'} class:del={l.t === '-'}>
          {#if onadd}
            <button class="n" onclick={() => (open = open === id ? '' : id)} aria-label={tr`Comment on line ${lineOf(l)}`}>{lineOf(l)}</button>
          {:else}<span class="n">{lineOf(l)}</span>{/if}
          <span class="m">{l.t}</span><code>{l.s.length > MAX ? `${l.s.slice(0, MAX)}…` : l.s}</code>
        </div>
        {#each (comments ?? []).filter((c) => c.file === file.path && c.line === lineOf(l) && c.side === (l.t === '-' ? 'old' : 'new')) as c}
          <div class="c"><span>{c.text}</span><button class="btn quiet" onclick={() => onremove(c)}>{tr`Delete`}</button></div>
        {/each}
        {#if open === id}
          <form class="c" onsubmit={(e) => { e.preventDefault(); add(l) }}>
            <input class="field" bind:value={text} {@attach focus} placeholder={tr`Comment on this line`} onkeydown={(e) => e.key === 'Escape' && (e.stopPropagation(), (open = ''))} />
            <button class="btn">{tr`Add`}</button>
          </form>
        {/if}
      {/each}
    {/each}
    {#if total > limit}<button class="btn quiet" onclick={() => (limit += 5000)}>{tr`Show ${total - limit} more {0:line|lines}`}</button>{/if}
  </div>
{/if}

<style>
  .diff { font: 0.82rem/1.7 var(--mono); overflow-x: auto; padding-bottom: 0.3rem; font-variant-ligatures: none; }
  .at { color: var(--dim); padding: 0.2rem 0.9rem 0.2rem 4.6rem; font-size: var(--tiny); background: var(--raise); white-space: pre; }
  .l { display: flex; min-width: max-content; }
  .n { width: 3.4rem; flex: none; text-align: right; padding-right: 0.65rem; color: var(--dim); user-select: none; font: inherit; }
  button.n:hover { color: var(--you-text); text-decoration: underline; }
  .m { width: 1.2rem; flex: none; text-align: center; user-select: none; color: var(--dim); }
  code { white-space: pre; tab-size: 4; padding-right: 1rem; font-size: inherit; }
  .add { background: var(--add); }
  .add .m { color: var(--ok); }
  .del { background: var(--del); }
  .del .m { color: var(--bad); }
  .c { position: sticky; left: 0; display: flex; gap: 0.5rem; align-items: center; font: 0.95rem/1.5 var(--sans); padding: 0.45rem 0.9rem 0.45rem 4.6rem; max-width: 50rem; }
  .c span { flex: 1; border: 1px solid var(--you); border-radius: 0.6rem; padding: 0.4rem 0.75rem; background: var(--you-soft); }
  .pad { padding: 0.7rem 0.9rem; }
</style>
