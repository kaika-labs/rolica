import { tr } from './lang.svelte.js'
import { act, store } from './store.svelte.js'

export const titled = (c) => c?.title || tr`New conversation`
export const placed = (p) => (!p ? '' : p.kind === 'desk' ? tr`General work` : p.name)

/** How a conversation stands, the most pressing first. */
export const STATES = {
  yours: { get text() { return tr`Waits for you` }, color: 'var(--you)' },
  working: { get text() { return tr`Working` }, color: 'var(--run)' },
  unread: { get text() { return tr`Something new` }, color: 'var(--note)' },
  idle: { get text() { return tr`Quiet` }, color: 'var(--dim)' },
}

/** What can be done with a conversation, the same wherever it is shown. */
export function chatMenu(c, rename) {
  const edit = (v) => act('chat.edit', { chat: c.id, ...v })
  const open = store.missions('', c.id).some((m) => !['merged', 'rejected', 'cancelled'].includes(m.status))
  const leave = () => store.view.chat === c.id && store.view.page === 'work' && store.go('home')
  return [
    rename && { icon: 'edit', text: tr`Rename`, on: rename },
    !c.archived && { icon: 'pin', text: c.pinned ? tr`Unpin` : tr`Keep at the top`, on: () => edit({ pinned: !c.pinned }) },
    // Whoever looks at it has read it, so it has to be left first.
    !c.archived && !c.unread && { icon: 'dot', text: tr`Mark as new`, on: () => (leave(), edit({ unread: true })) },
    { icon: 'copy', text: tr`Go on in a copy`, on: async () => { const n = await act('chat.fork', { chat: c.id }); if (n) store.openChat(n.id, '', n) } },
    c.archived
      ? { icon: 'undo', text: tr`Bring back`, on: () => act('chat.restore', { chat: c.id }) }
      : { icon: 'archive', text: tr`Put away`, ask: open ? tr`Not finished. Press again to cancel the work` : '', on: async () => { if (await act('chat.archive', { chat: c.id, cancel: open })) { leave(); store.toast(tr`Put away. You find it under All conversations.`, false) } } },
    { icon: 'trash', danger: true, text: tr`Delete`, ask: open ? tr`Press again: cancels the work and deletes for good` : tr`Press again to delete for good`, on: async () => { if (await act('chat.delete', { chat: c.id, cancel: open })) leave() } },
  ]
}
