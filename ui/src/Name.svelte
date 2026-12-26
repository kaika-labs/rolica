<script>
  import { titled } from './chats.js'
  import { tr } from './lang.svelte.js'
  import { act } from './store.svelte.js'
  /** The title of a conversation while it is being changed. An empty one lets Rolica choose. */
  let { chat, ondone } = $props()
  let over = false
  function end(e, keep) {
    if (over) return
    over = true
    const title = e.target.value.trim()
    if (keep && title !== titled(chat)) act('chat.edit', { chat: chat.id, title })
    ondone()
  }
  const begin = (n) => (n.focus(), n.select())
</script>

<input class="field" value={titled(chat)} aria-label={tr`Title of the conversation`} autocomplete="off" {@attach begin} onblur={(e) => end(e, true)}
  onkeydown={(e) => { if (e.isComposing) return; if (e.key === 'Enter') end(e, true); else if (e.key === 'Escape') end(e, false) }} />

<style>
  .field { padding: 0.25rem 0.6rem; min-width: 0; }
</style>
