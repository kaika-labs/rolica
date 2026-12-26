<script>
  import Icon from './Icon.svelte'
  /** A button that opens a list of things to do. `items` is asked each time: {icon, text, on, danger, ask, checked}, {head} or null. */
  let { label, items, icon = 'dots', size = 18, cls = 'btn small quiet square' } = $props()
  const id = $props.id()
  let button = $state()
  let list = $state()
  let shown = $state(false)
  /** Its lines stay while it fades. */
  let filled = $state(false)
  let point = null
  /** The one that was pressed once and asks whether it is meant. */
  let sure = $state(-1)
  const all = () => [...list.querySelectorAll('button')]

  function toggled(e) {
    shown = e.newState === 'open'
    sure = -1
    if (shown) {
      filled = true
      requestAnimationFrame(place)
    } else {
      point = null
      setTimeout(() => shown || (filled = false), 160)
    }
  }
  /** For the right button of the mouse: open where it is. */
  export function open(e) {
    e.preventDefault()
    point = [e.clientX, e.clientY]
    list.showPopover()
  }
  function place() {
    if (!list || !button) return
    const r = point ? { left: point[0], top: point[1], bottom: point[1] } : button.getBoundingClientRect()
    list.style.left = `${Math.max(8, Math.min(r.left, innerWidth - list.offsetWidth - 8))}px`
    list.style.top = `${r.bottom + 4 + list.offsetHeight > innerHeight - 8 ? Math.max(8, r.top - 4 - list.offsetHeight) : r.bottom + 4}px`
    list.style.visibility = 'visible'
    all()[0]?.focus({ preventScroll: true })
  }
  function pick(x, i) {
    if (x.ask && sure !== i) return (sure = i)
    list.hidePopover()
    x.on()
  }
  function key(e) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (!step) return
    e.preventDefault()
    const b = all()
    b[(b.indexOf(document.activeElement) + step + b.length) % b.length]?.focus()
  }
</script>

<button bind:this={button} class={cls} class:shown popovertarget={id} aria-haspopup="menu" aria-expanded={shown} aria-label={label} title={label}><Icon name={icon} {size} /></button>
<div {id} bind:this={list} class="menu" popover="auto" role="menu" tabindex="-1" aria-label={label} ontoggle={toggled} onkeydown={key}>
  {#if filled}
    {#each items().filter(Boolean) as x, i (i)}
      {#if x.head}<h3>{x.head}</h3>
      {:else}<button role={x.checked == null ? 'menuitem' : 'menuitemradio'} aria-checked={x.checked} class:danger={x.danger} class:sure={sure === i} onclick={() => pick(x, i)}>
        <Icon name={x.checked == null ? x.icon : x.checked ? 'check' : 'blank'} size={17} /><span>{sure === i ? x.ask : x.text}</span>
      </button>{/if}
    {/each}
  {/if}
</div>

<style>
  .menu { position: fixed; inset: auto; margin: 0; visibility: hidden; min-width: 13rem; max-width: min(22rem, 94vw); max-height: 90vh; overflow-y: auto; padding: 0.35rem; background: var(--panel); color: var(--text); border: 1px solid var(--line2); border-radius: 0.8rem; box-shadow: var(--far); opacity: 0; scale: 0.96; transform-origin: 0 0; transition: opacity var(--fast), scale var(--fast) var(--ease), display var(--fast) allow-discrete, overlay var(--fast) allow-discrete; }
  .menu:popover-open { opacity: 1; scale: 1; }
  @starting-style { .menu:popover-open { opacity: 0; scale: 0.96; } }
  h3 { font-size: var(--tiny); font-weight: 600; color: var(--dim); padding: 0.5rem 0.7rem 0.2rem; }
  .menu button { display: flex; align-items: center; gap: 0.7rem; width: 100%; min-height: 2.15rem; padding: 0.2rem 0.7rem; border-radius: 0.55rem; font-weight: 500; transition: background var(--fast); }
  .menu button:hover, .menu button:focus { background: var(--raise); outline: none; }
  .danger { color: var(--bad); }
  .menu .sure { background: var(--bad); color: light-dark(#fff, #2b0c07); }
</style>
