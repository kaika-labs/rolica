import { cubicOut } from 'svelte/easing'

const calm = matchMedia('(prefers-reduced-motion: reduce)')
/** How long something moves; not at all for whoever asked the system for that. */
export const ms = (n) => (calm.matches ? 0 : n)
export const isCalm = () => calm.matches

/** Something in a list makes room for itself, or gives it back. */
export function fold(node, { duration = 180 } = {}) {
  const s = getComputedStyle(node)
  const [h, top, bottom] = [node.offsetHeight, parseFloat(s.marginTop), parseFloat(s.marginBottom)]
  const o = +s.opacity
  return { duration: ms(duration), easing: cubicOut, css: (t) => `overflow:clip;min-height:0;height:${t * h}px;margin-top:${t * top}px;margin-bottom:${t * bottom}px;opacity:${t * o}` }
}
/** A window or a panel comes forward. */
export const pop = (_, { duration = 180, y = 8, scale = 0.98 } = {}) => ({ duration: ms(duration), easing: cubicOut, css: (t, u) => `opacity:${t};transform:translateY(${u * y}px) scale(${scale + t * (1 - scale)})` })
/** A panel at the side slides in from there. */
export const slip = (_, { duration = 240, x = 40 } = {}) => ({ duration: ms(duration), easing: cubicOut, css: (t, u) => `opacity:${t};transform:translateX(${u * x}px)` })
/** For `animate:flip`. */
export const move = { duration: (d) => ms(Math.min(280, 120 + d * 0.4)), easing: cubicOut }
