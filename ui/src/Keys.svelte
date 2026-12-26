<script>
  import Modal from './Modal.svelte'
  import { tr } from './lang.svelte.js'
  import { keys } from './lib.js'
  let { onclose } = $props()
  const ALL = [
    [tr`Go to and do`, [
      ['Ctrl K', tr`Find a conversation or a command`],
      ['Ctrl ⇧ O', tr`New conversation`],
      ['Alt ↑  Alt ↓', tr`Previous and next conversation`],
      ['Ctrl B', tr`Show or shrink the sidebar`],
      ['Ctrl ,', tr`Settings`],
      ['Ctrl /', tr`This list`],
      ['Esc', tr`Close what lies on top`],
    ]],
    [tr`Writing`, [
      ['Enter', tr`Send`],
      ['⇧ Enter', tr`New line`],
      ['↑', tr`Take up your last message, while the field is empty`],
      ['Ctrl V', tr`Paste text, or a picture or file as an attachment`],
    ]],
    [tr`Mouse`, [
      [tr`Drag`, tr`The edge of a panel changes its width; pressing it twice sets it back`],
      [tr`Right button`, tr`What can be done with a conversation`],
      [tr`Press twice`, tr`Rename a conversation in the sidebar`],
    ]],
  ]
</script>

<Modal title={tr`Keyboard shortcuts`} {onclose} width="38rem">
  {#each ALL as [name, rows]}
    <section><h3>{name}</h3>
      {#each rows as [k, what]}<div><span>{what}</span><span class="k">{#each k.split('  ') as one}<kbd>{keys(one)}</kbd>{/each}</span></div>{/each}
    </section>
  {/each}
</Modal>

<style>
  h3 { font-weight: 600; margin-bottom: 0.2rem; }
  div { display: flex; align-items: center; justify-content: space-between; gap: 1.5rem; padding: 0.4rem 0; border-top: 1px solid var(--line); color: var(--soft); }
  .k { display: flex; gap: 0.35rem; flex: none; }
  kbd { font: 500 var(--tiny) var(--sans); color: var(--text); background: var(--raise); border: 1px solid var(--line2); border-bottom-width: 2px; border-radius: 0.4rem; padding: 0.1rem 0.5rem; white-space: nowrap; }
</style>
