export const W = 236
export const H = 92
export const END = 138
const GX = 62
const GY = 26
const LANE = 10

/**
 * Left-to-right layers by longest path. A line that skips layers gets a narrow
 * lane in each layer it crosses, so it passes between the cards, not under them.
 */
export function layout(tasks) {
  const byKey = new Map(tasks.map((t) => [t.key, t]))
  const depth = new Map()
  const layer = (t) => {
    if (!depth.has(t.id)) {
      depth.set(t.id, 0)
      depth.set(t.id, Math.max(0, ...t.depends_on.map((k) => byKey.get(k)).filter(Boolean).map((d) => layer(d) + 1)))
    }
    return depth.get(t.id)
  }
  // A dependency reached through another one adds a line but no information.
  const reach = (k, seen = new Set()) => {
    for (const d of byKey.get(k)?.depends_on ?? []) if (!seen.has(d)) seen.add(d) && reach(d, seen)
    return seen
  }
  const direct = (t) => t.depends_on.filter((k) => byKey.has(k) && !t.depends_on.some((o) => o !== k && reach(o).has(k)))

  const cols = []
  for (const t of tasks) (cols[layer(t)] ??= []).push({ id: t.id, h: H, near: [] })
  const seat = new Map(cols.flat().map((n) => [n.id, n]))
  const used = new Set(tasks.flatMap((t) => t.depends_on))
  const wires = []
  const wire = (from, to, a, b) => {
    const via = []
    for (let l = a + 1; l < b; l++) {
      const n = { id: `${from}>${to}@${l}`, h: LANE, near: [] }
      cols[l].push(n)
      seat.set(n.id, n)
      via.push(n)
    }
    const path = [seat.get(from), ...via, seat.get(to)]
    path.forEach((n, i) => n?.near.push(...[path[i - 1], path[i + 1]].filter(Boolean)))
    wires.push({ from, to, via })
  }
  for (const t of tasks) {
    const d = direct(t)
    if (!d.length) wire('start', t.id, -1, 0)
    for (const k of d) wire(byKey.get(k).id, t.id, layer(byKey.get(k)), layer(t))
    if (!used.has(t.key)) wire(t.id, 'end', layer(t), cols.length)
  }

  const place = (col) => {
    const total = col.reduce((s, n) => s + n.h + GY, -GY)
    let y = -total / 2
    for (const n of col) {
      n.y = y + n.h / 2
      y += n.h + GY
    }
    return total
  }
  cols.forEach(place)
  for (let pass = 0; pass < 6; pass++) {
    for (const col of pass % 2 ? cols.toReversed() : cols) {
      const pull = new Map(col.map((n) => [n, n.near.length ? n.near.reduce((s, m) => s + m.y, 0) / n.near.length : n.y]))
      col.sort((a, b) => pull.get(a) - pull.get(b))
      place(col)
    }
  }
  const height = Math.max(H, ...cols.map(place))
  const mid = height / 2
  const x = (l) => END + GX + l * (W + GX)
  const right = x(cols.length)

  const pos = new Map()
  cols.forEach((col, l) => col.forEach((n) => n.h === H && pos.set(n.id, { x: x(l), y: mid + n.y - H / 2 })))
  const edges = wires.map(({ from, to, via }) => {
    const p = pos.get(from)
    const q = pos.get(to)
    const l0 = from === 'start' ? -1 : Math.round((p.x - x(0)) / (W + GX))
    const pts = [
      p ? [p.x + W, p.y + H / 2] : [END, mid],
      ...via.flatMap((n, i) => [[x(l0 + 1 + i), mid + n.y], [x(l0 + 1 + i) + W, mid + n.y]]),
      q ? [q.x, q.y + H / 2] : [right, mid],
    ]
    const parts = []
    for (let i = 0; i + 1 < pts.length; i++) {
      const [a, b] = [pts[i], pts[i + 1]]
      const c = (b[0] - a[0]) / 2
      parts.push([a, [a[0] + c, a[1]], [b[0] - c, b[1]], b])
    }
    return { id: `${from}>${to}`, from, to, parts, d: `M${pts[0]}${parts.map((s) => `C${s[1]} ${s[2]} ${s[3]}`).join('')}` }
  })
  return { pos, edges, width: right + END, height, mid, right }
}

/** Point at fraction t of an edge. */
export function along(parts, t) {
  const n = Math.min(parts.length - 1, Math.floor(t * parts.length))
  const p = parts[n]
  const s = t * parts.length - n
  const u = 1 - s
  const f = (i) => u * u * u * p[0][i] + 3 * u * u * s * p[1][i] + 3 * u * s * s * p[2][i] + s * s * s * p[3][i]
  return [f(0), f(1)]
}
