<script>
  import Icon from './Icon.svelte'
  import { chatMenu, placed, STATES, titled } from './chats.js'
  import { tr } from './lang.svelte.js'
  import { ago, keys as keyNames } from './lib.js'
  import { look } from './look.svelte.js'
  import { pop } from './motion.js'
  import { act, get, store } from './store.svelte.js'

  /** One field to go anywhere and do anything from the keyboard. */
  let { onclose, onadd, onkeys } = $props()
  let words = $state('')
  let at = $state(0)
  let found = $state.raw([])
  let list = $state()

  /** Letters without their marks, so that "tro chuyen" finds "trò chuyện". */
  const bare = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').replace(/đ/gi, 'd').toLowerCase()
  const chat = store.view.page === 'work' ? store.chat[store.view.chat] : null
  const size = (n) => act('settings.set', { key: 'text_size', value: Math.min(250, Math.max(70, look.size + n)) }).then(() => look.load())
  const DO = [
    ['plus', tr`New conversation`, () => store.begin(chat?.project), 'Ctrl ⇧ O'],
    ['home', tr`Home`, () => store.go('home')],
    ['chat', tr`All conversations`, () => store.search()],
    ['addfolder', tr`Add a project`, () => onadd()],
    ['team', tr`Team`, () => store.go('team')],
    ['box', tr`Toolbox`, () => store.go('kit')],
    ['key', tr`AI accounts`, () => store.go('accounts')],
    ['system', tr`Settings`, () => store.go('settings'), 'Ctrl ,'],
    ['side', look.slim ? tr`Show the sidebar` : tr`Make the sidebar small`, () => look.set('slim', !look.slim), 'Ctrl B'],
    ['sun', tr`Light background`, () => look.set('theme', 'light')],
    ['moon', tr`Dark background`, () => look.set('theme', 'dark')],
    ['text', tr`Larger text`, () => size(10)],
    ['text', tr`Smaller text`, () => size(-10)],
    ['keys', tr`Keyboard shortcuts`, () => onkeys(), 'Ctrl /'],
  ].map(([icon, text, on, keys]) => ({ id: text, icon, text, on, keys }))
  const HERE = chat ? chatMenu(chat).filter((x) => x && !x.ask && !x.danger).map((x) => ({ id: `here ${x.text}`, icon: x.icon, text: x.text, note: titled(chat), on: x.on })) : []
  const talk = (c, note) => ({ id: c.id, state: store.chatState(c), text: titled(c), note: note || `${placed(store.project[c.project])} · ${ago(c.active, store.now)}`, on: () => store.openChat(c.id, undefined, c) })

  $effect(() => {
    const text = words.trim()
    if (text.length < 2) return void (found = [])
    const t = setTimeout(() => get('chat.search', { text }).then((r) => words.trim() === text && (found = r), () => {}), 160)
    return () => clearTimeout(t)
  })
  let groups = $derived.by(() => {
    const w = bare(words).split(/\s+/).filter(Boolean)
    const has = (...s) => ((t) => w.every((x) => t.includes(x)))(bare(s.join(' ')))
    const chats = store.chats('', 'active')
    if (!w.length) return [[tr`Lately`, chats.slice(0, 6).map((c) => talk(c))], [tr`In this conversation`, HERE], [tr`Go to and do`, DO]].filter((g) => g[1].length)
    const near = chats.filter((c) => has(c.title, placed(store.project[c.project])))
    const seen = new Set(near.map((c) => c.id))
    const deep = found.filter((x) => !seen.has(x.chat.id) && !(x.chat.id in store.gone)).map((x) => talk(store.chat[x.chat.id] ?? x.chat, x.said))
    return [
      [tr`Conversations`, [...near.map((c) => talk(c)), ...deep].slice(0, 12)],
      [tr`Projects`, store.projects.filter((p) => has(placed(p))).slice(0, 5).map((p) => ({ id: p.id, icon: 'folder', text: placed(p), note: tr`Begin a conversation here`, on: () => store.begin(p.id) }))],
      [tr`Go to and do`, [...HERE, ...DO].filter((x) => has(x.text))],
    ].filter((g) => g[1].length)
  })
  let all = $derived(groups.flatMap((g) => g[1]))
  $effect(() => {
    words
    at = 0
  })
  function go(x) {
    onclose()
    x?.on()
  }
  function key(e) {
    if (e.isComposing) return
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (step && all.length) {
      at = (at + step + all.length) % all.length
      requestAnimationFrame(() => list.querySelector('.on')?.scrollIntoView({ block: 'nearest' }))
    } else if (e.key === 'Enter') go(all[at])
    else return
    e.preventDefault()
  }
  const show = (n) => (n.showModal(), () => n.close())
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} transition:pop={{ duration: 140, y: -8 }} aria-label={tr`Search and commands`} oncancel={(e) => (e.preventDefault(), onclose())} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="in">
    <label><Icon name="search" size={18} /><input bind:value={words} onkeydown={key} placeholder={tr`Find a conversation or say what to do`} aria-label={tr`Search and commands`} role="combobox" aria-expanded="true" aria-controls="found" aria-activedescendant={all[at] ? `f${at}` : undefined} autocomplete="off" spellcheck="false" /><kbd>Esc</kbd></label>
    <div class="list" id="found" role="listbox" aria-label={tr`Found`} bind:this={list}>
      {#each groups as [name, items] (name)}
        <h3>{name}</h3>
        {#each items as x (x.id)}
          {@const i = all.indexOf(x)}
          <button id="f{i}" role="option" aria-selected={i === at} tabindex="-1" class:on={i === at} onpointermove={() => (at = i)} onclick={() => go(x)}>
            {#if x.state}<i class={x.state} style:--c={STATES[x.state].color}></i>{:else}<Icon name={x.icon} size={17} />{/if}
            <span class="cut">{x.text}</span>{#if x.note}<small class="cut">{x.note}</small>{/if}
            {#if x.keys}<kbd>{keyNames(x.keys)}</kbd>{/if}
          </button>
        {/each}
      {:else}<p>{tr`Nothing found. Try fewer or other words.`}</p>{/each}
    </div>
  </div>
</dialog>

<style>
  dialog { width: min(42rem, 94vw); margin: 11vh auto auto; overflow: hidden; }
  .in { display: flex; flex-direction: column; max-height: min(70vh, 36rem); }
  label { display: flex; align-items: center; gap: 0.8rem; padding: 0 1.1rem; color: var(--dim); border-bottom: 1px solid var(--line); flex: none; }
  input { flex: 1; min-width: 0; height: 3.4rem; border: 0; outline: none; background: none; color: var(--text); font-size: 1.1rem; }
  input::placeholder { color: var(--dim); }
  kbd { font: 500 var(--tiny) var(--sans); color: var(--dim); background: var(--raise); border: 1px solid var(--line); border-radius: 0.4rem; padding: 0.05rem 0.4rem; white-space: nowrap; flex: none; }
  .list { overflow-y: auto; padding: 0.4rem; scroll-padding: 2rem 0.5rem; }
  h3 { font-size: var(--tiny); font-weight: 500; color: var(--dim); padding: 0.55rem 0.75rem 0.25rem; }
  .list button { display: flex; align-items: center; gap: 0.75rem; width: 100%; min-height: 2.4rem; padding: 0.2rem 0.75rem; border-radius: 0.6rem; color: var(--soft); }
  .list button.on { background: var(--raise); color: var(--text); }
  .list button > .cut:first-of-type { flex: 0 1 auto; font-weight: 500; }
  small { flex: 1 1 0; font-size: 0.9rem; color: var(--dim); }
  button kbd { margin-left: auto; }
  i { width: 0.5rem; height: 0.5rem; margin: 0 0.3rem; border-radius: 50%; background: var(--c); flex: none; }
  i.idle { background: none; border: 1.5px solid var(--line2); }
  p { padding: 1.2rem; color: var(--dim); text-align: center; }
</style>
