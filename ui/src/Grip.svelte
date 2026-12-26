<script>
  import { tr } from './lang.svelte.js'
  import { look } from './look.svelte.js'

  /** The edge of a panel, to drag it wider or narrower. It lies on that edge of its parent, whose
      size is kept as `look.panes[name]`, in rem, so that it grows with the text. */
  let { name, edge = 'right', min = 12, max = 40, label = tr`Drag to change the width`, onfold = null } = $props()
  const flat = $derived(edge === 'top')
  let grip = $state()
  let from = $state(null)
  const now = () => (flat ? grip.parentElement.offsetHeight : grip.parentElement.offsetWidth) / look.rem
  /** Some room always stays for the rest. */
  const most = () => Math.min(max, ((flat ? innerHeight * 0.7 : innerWidth * 0.62)) / look.rem)
  const set = (rem) => look.pane(name, Math.round(Math.min(most(), Math.max(min, rem)) * 100) / 100)

  function down(e) {
    if (e.button) return
    e.preventDefault()
    grip.setPointerCapture(e.pointerId)
    from = { at: flat ? e.clientY : e.clientX, size: now() }
    document.documentElement.classList.add('dragging', ...(flat ? ['flat'] : []))
  }
  function drag(e) {
    if (!from) return
    const d = ((flat ? e.clientY : e.clientX) - from.at) / look.rem
    const to = from.size + (edge === 'right' ? d : -d)
    // Pushed far beyond the smallest size it goes away altogether.
    if (onfold && to < min * 0.55) return end(), onfold()
    set(to)
  }
  function end() {
    if (!from) return
    from = null
    document.documentElement.classList.remove('dragging', 'flat')
    look.keep()
  }
  function key(e) {
    const grow = { right: 'ArrowRight', left: 'ArrowLeft', top: 'ArrowUp' }[edge]
    const shrink = { right: 'ArrowLeft', left: 'ArrowRight', top: 'ArrowDown' }[edge]
    if (e.key === grow) set(now() + 1.5)
    else if (e.key === shrink) set(now() - 1.5)
    else if (e.key === 'Enter') look.pane(name, null)
    else return
    e.preventDefault()
    look.keep()
  }
  $effect(() => end)
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div bind:this={grip} class="grip {edge}" class:held={from} role="separator" tabindex="0" aria-orientation={flat ? 'horizontal' : 'vertical'} aria-label={label} aria-valuenow={Math.round(look.panes[name] ?? 0)} title={tr`${label}. Press twice for the usual size.`}
  onpointerdown={down} onpointermove={drag} onpointerup={end} onpointercancel={end} onlostpointercapture={end} onkeydown={key} ondblclick={() => (look.pane(name, null), look.keep())}></div>

<style>
  .grip { position: absolute; z-index: 6; touch-action: none; outline-offset: -2px; }
  .right, .left { top: 0; bottom: 0; width: 9px; cursor: col-resize; }
  .right { right: -5px; }
  .left { left: -5px; }
  .top { left: 0; right: 0; top: -5px; height: 9px; cursor: row-resize; }
  .grip::after { content: ''; position: absolute; background: var(--run); border-radius: 2px; opacity: 0; transition: opacity var(--fast) 60ms; }
  .right::after, .left::after { inset: 0 3px; }
  .top::after { inset: 3px 0; }
  .grip:hover::after { opacity: 0.55; }
  .held::after { opacity: 1 !important; }
</style>
