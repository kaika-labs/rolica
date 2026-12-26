<script>
  import Icon from './Icon.svelte'
  import { tr } from './lang.svelte.js'
  import { pop } from './motion.js'
  let { title, onclose, width = '34rem', children } = $props()
  const show = (n) => {
    n.showModal()
    // The browser would pick the button that closes it, and what is typed would go nowhere.
    n.querySelector('.body form .field:not(select)')?.focus({ preventScroll: true })
    return () => n.close()
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<dialog {@attach show} transition:pop style:width="min({width}, 94vw)" aria-label={title} oncancel={(e) => (e.preventDefault(), onclose())} onmousedown={(e) => e.target === e.currentTarget && onclose()}>
  <div class="in">
    <header><h2>{title}</h2><button class="btn quiet square" aria-label={tr`Close`} onclick={onclose}><Icon name="close" size={18} /></button></header>
    <div class="body">{@render children()}</div>
  </div>
</dialog>

<style>
  dialog { overflow: hidden; }
  .in { display: flex; flex-direction: column; max-height: min(88vh, 60rem); }
  header { display: flex; align-items: center; gap: 1rem; padding: 1.1rem 0.8rem 0.3rem 1.5rem; }
  h2 { flex: 1; margin: 0 !important; font-size: 1.15rem !important; font-weight: 700; letter-spacing: -0.01em; }
  .body { padding: 0.6rem 1.5rem 1.5rem; overflow-y: auto; display: grid; gap: 1rem; }
</style>
