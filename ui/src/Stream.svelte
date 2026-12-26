<script>
  import { untrack } from 'svelte'
  import Md from './Md.svelte'
  import { isCalm } from './motion.js'
  /** Text as it is being written. It arrives in lumps and is let out evenly, so that it can be read along. */
  let { text } = $props()
  // What was there before the page looked needs no show.
  let at = $state(untrack(() => text.length))
  let was = untrack(() => text)
  $effect(() => {
    const goal = text
    // Only the end of a very long answer is kept, and a new answer begins anew.
    if (!goal.startsWith(was.slice(0, 40)) || isCalm()) at = goal.length
    was = goal
    if (untrack(() => at) >= goal.length) return
    let last = performance.now()
    let id = requestAnimationFrame(function go(now) {
      if (now - last >= 30) {
        // All that waits is out within a third of a second.
        at = Math.min(goal.length, at + Math.max(1, Math.ceil(((goal.length - at) * (now - last)) / 330)))
        last = now
      }
      if (at < goal.length) id = requestAnimationFrame(go)
    })
    return () => cancelAnimationFrame(id)
  })
</script>

<div class="stream"><Md live text={text.slice(0, at)} /></div>

<style>
  .stream :global(.md > :last-child)::after { content: ''; display: inline-block; width: 0.5em; height: 0.5em; margin-left: 0.35em; border-radius: 50%; background: var(--run); animation: wait 1s ease-in-out infinite; }
</style>
