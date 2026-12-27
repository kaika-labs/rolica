<script>
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { fileKind, size } from './lib.js'
  import { fold, pop } from './motion.js'
  import { store } from './store.svelte.js'

  /** Where the user writes. What is written stays under `id` until it is sent, also when the window is closed.
      `onsend(text, files)` says whether it arrived. */
  let { id, onsend, placeholder, label, rows = 1, large = false, disabled = false, plain = false, send: button = '', onstop = null, last = '', below = null } = $props()
  let input = $state()
  let picker = $state()
  let text = $derived(store.drafts[id] ?? '')
  let files = $derived(store.bags[id] ?? [])
  let busy = $state(false)
  let over = $state(false)
  let ready = $derived((text.trim() || files.length) && !busy && !disabled && files.every((f) => f.path))
  const write = (t) => store.draft(id, t)

  export function focus(t) {
    if (t != null) write(t)
    input?.focus()
    // To the end, where one goes on writing.
    if (t != null) requestAnimationFrame(() => input?.setSelectionRange(t.length, t.length))
  }
  async function send() {
    if (!ready) return
    const [t, bag, to] = [text.trim(), files, id]
    busy = true
    store.draft(to, '')
    store.bags[to] = []
    const ok = await onsend(t, bag.map((f) => f.path))
    busy = false
    if (ok) return bag.forEach((f) => f.look && URL.revokeObjectURL(f.look))
    // What was written meanwhile comes after it.
    store.draft(to, [t, store.drafts[to]].filter(Boolean).join('\n'))
    store.bags[to] = [...bag, ...(store.bags[to] ?? [])]
  }
  function key(e) {
    if (e.isComposing) return
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault()
      send()
    } else if (e.key === 'ArrowUp' && !text && last) {
      e.preventDefault()
      focus(last)
    }
  }
  const add = (list) => [...list].forEach((f) => store.bring(id, f))
  function paste(e) {
    if (plain || !e.clipboardData.files.length) return
    e.preventDefault()
    add(e.clipboardData.files)
  }
  const carries = (e) => !plain && !disabled && e.dataTransfer?.types.includes('Files')
  function dragover(e) {
    if (!carries(e)) return
    e.preventDefault()
    over = true
  }
  function drop(e) {
    over = false
    if (!carries(e)) return
    e.preventDefault()
    add(e.dataTransfer.files)
    input.focus()
  }
</script>

<svelte:window ondragover={dragover} ondragleave={(e) => !e.relatedTarget && (over = false)} ondrop={drop} />
<div class="box" class:large class:over>
  {#if files.length}
    <ul>
      {#each files as f (f.id)}
        <li class:bad={f.error} title={f.error || f.name} transition:fold>
          {#if f.look}<img src={f.look} alt="" />{:else}<span class="ic"><Icon name={fileKind(f.name) === 'image' ? 'image' : 'file'} size={17} /></span>{/if}
          <span class="n"><b class="cut">{f.name}</b><small class="cut">{f.error || (f.path ? size(f.size) : tr`${Math.round(f.part * 100)}% copied`)}</small></span>
          <button type="button" aria-label={tr`Remove ${f.name}`} title={tr`Remove`} onclick={() => store.unbring(id, f)}><Icon name="close" size={14} /></button>
          {#if !f.path && !f.error}<i style:width="{f.part * 100}%"></i>{/if}
        </li>
      {/each}
    </ul>
  {/if}
  <textarea data-kept bind:this={input} bind:value={() => text, write} onkeydown={key} onpaste={paste} {rows} {disabled} {placeholder} aria-label={label}></textarea>
  <div class="bar">
    {#if !plain}
      <button type="button" class="btn quiet square add" {disabled} title={tr`Add files. You can also drop them here or paste a picture`} aria-label={tr`Add files`} onclick={() => picker.click()}><Icon name="clip" size={18} /></button>
      <input bind:this={picker} type="file" multiple hidden onchange={(e) => (add(e.target.files), (e.target.value = ''), input.focus())} />
    {/if}
    {@render below?.()}
    <span class="grow"></span>
    {#if onstop && !text.trim() && !files.length}
      <button type="button" class="go stop" onclick={onstop} title={tr`Stop this answer`} aria-label={tr`Stop this answer`} in:pop={{ y: 0, scale: 0.8 }}><Icon name="stop" size={17} /></button>
    {:else}
      <button type="button" class="go" class:wide={button} onclick={send} disabled={!ready} aria-label={button || tr`Send`} title={button ? '' : tr`Send`}>{button}<Icon name="send" size={17} /></button>
    {/if}
  </div>
  {#if over}<div class="drop" transition:pop={{ y: 0 }}><Icon name="clip" size={20} />{tr`Drop the files here`}</div>{/if}
</div>

<style>
  .box { position: relative; background: var(--panel); border: 1px solid var(--line2); border-radius: 1.15rem; box-shadow: var(--near); transition: border-color var(--mid), box-shadow var(--mid); }
  .box:hover { border-color: color-mix(in srgb, var(--dim) 45%, var(--line2)); }
  .box:focus-within { border-color: color-mix(in srgb, var(--dim) 75%, transparent); box-shadow: 0 0.25rem 1.2rem var(--shade); }
  .large { border-radius: 1.3rem; }
  textarea { display: block; width: 100%; border: 0; outline: none; background: none; resize: none; padding: 0.8rem 1rem 0.2rem; field-sizing: content; max-height: 40vh; line-height: 1.55; }
  .large textarea { padding: 1.05rem 1.2rem 0.3rem; font-size: 1.07rem; min-height: 5rem; }
  textarea::placeholder { color: var(--dim); }
  .bar { display: flex; align-items: center; gap: 0.35rem; padding: 0.3rem 0.45rem 0.45rem; min-width: 0; }
  .add { border-radius: 0.8rem; }
  .go { min-width: 2.35rem; height: 2.35rem; border-radius: 0.85rem; display: inline-flex; align-items: center; justify-content: center; gap: 0.5rem; background: var(--ink); color: var(--ink-text); flex: none; font-weight: 600; transition: background var(--mid), color var(--mid), transform var(--fast) var(--ease); }
  .go.wide { padding: 0 1rem; }
  .go:disabled { background: var(--lift); color: var(--dim); }
  .go:not(:disabled):hover { background: color-mix(in srgb, var(--ink) 86%, var(--bg)); }
  .go:not(:disabled):active { transform: scale(0.93); }
  ul { list-style: none; margin: 0; padding: 0.6rem 0.6rem 0; display: flex; flex-wrap: wrap; gap: 0.45rem; }
  li { position: relative; display: flex; align-items: center; gap: 0.55rem; max-width: 16rem; padding: 0.3rem 0.35rem; border: 1px solid var(--line); border-radius: 0.7rem; background: var(--raise); overflow: hidden; }
  li img, .ic { width: 2.1rem; height: 2.1rem; border-radius: 0.45rem; object-fit: cover; flex: none; }
  .ic { display: grid; place-items: center; background: var(--panel); color: var(--soft); }
  .n { min-width: 0; line-height: 1.3; }
  b { display: block; font-weight: 500; font-size: 0.93rem; }
  small { display: block; font-size: var(--tiny); color: var(--dim); }
  .bad small { color: var(--bad); }
  li button { width: 1.8rem; height: 1.8rem; border-radius: 0.45rem; display: grid; place-items: center; color: var(--dim); flex: none; }
  li button:hover { background: var(--lift); color: var(--text); }
  li > i { position: absolute; left: 0; bottom: 0; height: 2px; background: var(--run); transition: width var(--mid) linear; }
  .drop { position: absolute; inset: -1px; border-radius: inherit; display: flex; align-items: center; justify-content: center; gap: 0.7rem; background: var(--run-soft); color: var(--run); border: 1.5px dashed var(--run); font-weight: 600; pointer-events: none; }
</style>
