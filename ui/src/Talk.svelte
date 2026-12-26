<script>
  import Avatar from './Avatar.svelte'
  import { tr } from './lang.svelte.js'
  import { clock } from './lib.js'
  import { store } from './store.svelte.js'
  let { mission, notes } = $props()
  let tasks = $derived(store.tasks(mission.id))
  const who = (k) => (k === 'leader' ? { role: 'leader', name: tr`Leader` } : k === 'all' ? { role: 'team', name: tr`the whole team` } : ((t) => ({ role: t?.role ?? k, name: t?.title ?? k }))(tasks.find((t) => t.key === k)))
  const last = (n) => n.scrollIntoView({ block: 'nearest' })
</script>

<div class="talk">
  {#each notes as n (n.id)}
    <p {@attach last}><Avatar role={who(n.from).role} size={28} /><span><b>{who(n.from).name}</b> <small>{n.asks ? tr`asks` : n.answers ? tr`answers` : tr`writes to`} {who(n.to).name} · {clock(n.at)}</small><br />{n.text}</span></p>
  {:else}<p class="dim">{tr`The members have not needed to talk to each other yet.`}</p>{/each}
</div>

<style>
  .talk { height: 100%; align-content: start; overflow-y: auto; padding: 0.8rem 1.2rem; display: grid; gap: 0.8rem; }
  p { display: flex; gap: 0.8rem; font-size: 0.94rem; line-height: 1.5; overflow-wrap: anywhere; animation: rise 0.3s var(--ease); }
  b { font-weight: 600; }
  small { color: var(--dim); }
</style>
