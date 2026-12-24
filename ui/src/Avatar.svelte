<script>
  import Icon from './Icon.svelte'
  import { harness } from './lib.js'
  let { role, size = 40, busy = false, cli = '', title = '' } = $props()
  // Hues that are neither the user's amber nor the team's teal.
  const HUES = [25, 135, 250, 285, 335, 220, 110]
  let hue = $derived(HUES[[...(role ?? '')].reduce((n, c) => (n * 31 + c.charCodeAt(0)) % 9973, 7) % HUES.length])
</script>

<span class="a" class:busy style:--h={hue} style:--s="calc({size / 16} * var(--unit, 1rem))" {title}>
  <span class="t"><Icon name={role} size={Math.round(size * 0.52)} /></span>
  {#if cli}<b style:--c={harness(cli).color}>{harness(cli).mark}</b>{/if}
</span>

<style>
  .a { position: relative; width: var(--s); height: var(--s); flex: none; display: grid; }
  .t { display: grid; place-items: center; border-radius: 34%; background: light-dark(oklch(0.93 0.045 var(--h)), oklch(0.32 0.05 var(--h))); color: light-dark(oklch(0.42 0.1 var(--h)), oklch(0.85 0.07 var(--h))); }
  .busy::before { content: ''; position: absolute; inset: -3px; border-radius: 38%; border: 2px solid var(--run); animation: beat 1.8s ease-in-out infinite; }
  @keyframes beat { 50% { opacity: 0.25; transform: scale(1.06); } }
  b { position: absolute; right: -0.44em; bottom: -0.44em; min-width: 1.64em; height: 1.64em; border-radius: 0.5em; display: grid; place-items: center; font-size: calc(0.64 * var(--unit, 1rem)); line-height: 1; font-weight: 700; color: light-dark(#fff, #10201c); background: var(--c); border: 2px solid var(--panel); box-sizing: content-box; }
</style>
