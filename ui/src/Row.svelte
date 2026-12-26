<script>
  import Icon from './Icon.svelte'
  import Menu from './Menu.svelte'
  import Name from './Name.svelte'
  import { chatMenu, STATES, titled } from './chats.js'
  import { tr } from './lang.svelte.js'
  import { store } from './store.svelte.js'

  /** One conversation in a list. */
  let { chat, note = '', deep = false } = $props()
  let naming = $state(false)
  let menu = $state()
  let state = $derived(store.chatState(chat))
  let on = $derived(store.view.page === 'work' && store.view.chat === chat.id)
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="line" class:on class:deep data-chat={chat.id} oncontextmenu={(e) => naming || menu.open(e)}>
  {#if naming}<Name {chat} ondone={() => (naming = false)} />
  {:else}
    <button class="open" class:new={state === 'unread' || state === 'yours'} aria-current={on ? 'page' : undefined} onclick={() => store.openChat(chat.id, undefined, chat)} ondblclick={() => (naming = true)} title={`${titled(chat)} · ${STATES[state].text}`}>
      <i class={state} style:--c={STATES[state].color}></i><span class="cut grow">{titled(chat)}{#if note}<small class="cut">{note}</small>{/if}</span>
      {#if chat.pinned}<span class="pin"><Icon name="pin" size={14} /></span>{/if}
    </button>
    <span class="more"><Menu bind:this={menu} label={tr`More for “${titled(chat)}”`} items={() => chatMenu(chat, () => (naming = true))} /></span>
  {/if}
</div>

<style>
  .line { display: flex; align-items: center; border-radius: 0.65rem; min-height: 2.15rem; transition: background var(--fast); }
  .line:hover { background: color-mix(in srgb, var(--lift) 65%, transparent); }
  .line.on { background: var(--lift); }
  .open { flex: 1; min-width: 0; display: flex; align-items: center; gap: 0.7rem; min-height: 2.15rem; padding: 0.1rem 0.3rem 0.1rem 0.8rem; border-radius: inherit; color: var(--soft); transition: color var(--fast); }
  .open:hover { color: var(--text); }
  .deep .open { padding-left: 1.25rem; }
  .on .open, .new { color: var(--text); }
  .new { font-weight: 600; }
  small { display: block; font-size: var(--tiny); color: var(--dim); font-weight: 400; }
  i { width: 0.5rem; height: 0.5rem; border-radius: 50%; flex: none; background: var(--c); transition: background var(--mid); }
  .idle { background: none; border: 1.5px solid var(--line2); }
  .working { animation: beat 1.4s infinite; }
  @keyframes beat { 50% { box-shadow: 0 0 0 0.22rem color-mix(in srgb, var(--c) 28%, transparent); } }
  .pin { color: var(--dim); }
  /* There for who comes near, by hand or by keyboard; always where nothing can hover. */
  .more { width: 0; overflow: hidden; }
  .line:hover .more, .line:focus-within .more, .line.on .more, .more:has(:global(.shown)) { width: auto; overflow: visible; }
  @media (hover: none) { .more { width: auto; overflow: visible; } }
</style>
