import DOMPurify from 'dompurify'
import { marked } from 'marked'

marked.setOptions({ gfm: true, breaks: true })
DOMPurify.addHook('afterSanitizeAttributes', (n) => {
  if (n.tagName === 'A') {
    n.setAttribute('target', '_blank')
    n.setAttribute('rel', 'noreferrer noopener')
  }
})
/** Agents write this text, so it is sanitised and may not load anything from the network. */
export const md = (s) => DOMPurify.sanitize(marked.parse(s ?? ''), { FORBID_TAGS: ['img', 'style', 'form', 'input', 'svg', 'video', 'audio'], FORBID_ATTR: ['style'] })

/** Text for a single line, without the marks of Markdown. */
export const plain = (s) => (s ?? '').replace(/[*#`>|]/g, '').replace(/\s+/g, ' ').trim()

export const HARNESS = {
  claude: { name: 'Claude', maker: 'Anthropic', account: 'tài khoản Claude', color: 'light-dark(#a8431e, #f0936d)', mark: 'C' },
  codex: { name: 'Codex', maker: 'OpenAI', account: 'tài khoản ChatGPT', color: 'light-dark(#1f7a55, #8fd3b0)', mark: 'X' },
  copilot: { name: 'GitHub Copilot', maker: 'GitHub', account: 'tài khoản GitHub', color: 'light-dark(#7446c9, #bfa5f5)', mark: 'P' },
  opencode: { name: 'OpenCode', maker: 'OpenCode', account: 'không cần tài khoản để thử', color: 'light-dark(#5e625c, #d5cfc4)', mark: 'O' },
  agy: { name: 'Antigravity', maker: 'Google', account: 'tài khoản Google', color: 'light-dark(#2563c0, #86b7f7)', mark: 'A' },
}
export const harness = (n) => HARNESS[n] ?? { name: n ?? '', maker: '', account: '', color: 'var(--dim)', mark: (n ?? '?')[0]?.toUpperCase() }

export const TASK = {
  pending: { text: 'Đang chờ', color: 'var(--dim)' },
  running: { text: 'Đang làm', color: 'var(--run)' },
  integrating: { text: 'Đang ghép vào', color: 'var(--run)' },
  done: { text: 'Xong', color: 'var(--ok)' },
  blocked: { text: 'Bị vướng', color: 'var(--bad)' },
  cancelled: { text: 'Đã bỏ', color: 'var(--dim)' },
}
export const MISSION = {
  awaiting_approval: { text: 'Chờ bạn duyệt kế hoạch', color: 'var(--you-text)', yours: true },
  running: { text: 'Đội đang làm', color: 'var(--run)' },
  wrapping_up: { text: 'Đang kiểm tra lần cuối', color: 'var(--run)' },
  in_review: { text: 'Chờ bạn xem kết quả', color: 'var(--you-text)', yours: true },
  merging: { text: 'Đang đưa kết quả vào', color: 'var(--run)' },
  merged: { text: 'Đã nhận kết quả', color: 'var(--ok)' },
  rejected: { text: 'Đã bỏ', color: 'var(--dim)' },
  cancelled: { text: 'Đã huỷ', color: 'var(--dim)' },
}
export const RUN = {
  running: { text: 'Đang làm', color: 'var(--run)' },
  completed: { text: 'Xong', color: 'var(--ok)' },
  failed: { text: 'Gặp lỗi', color: 'var(--bad)' },
  handed_off: { text: 'Đã bàn giao cho người khác', color: 'var(--you-text)' },
  cancelled: { text: 'Đã dừng', color: 'var(--dim)' },
  interrupted: { text: 'Bị ngắt', color: 'var(--you-text)' },
}
export const ACCESS = {
  read: ['Chỉ xem', 'Đọc tài liệu và tìm hiểu, không thay đổi gì'],
  verify: ['Chạy thử', 'Thử trong bản sao riêng, mọi thay đổi đều bị bỏ đi'],
  write: ['Tạo và sửa', 'Tạo và sửa tệp trong bản sao; bạn xem trước khi nhận'],
}
export const KIND = {
  mcp: ['Kết nối', 'MCP server', 'link'],
  skill: ['Kỹ năng', 'skill', 'skill'],
  plugin: ['Gói mở rộng', 'plugin', 'box'],
}
const WINDOW = { five_hour: '5 giờ', seven_day: 'Tuần này', month: 'Tháng này' }
export const windowName = (n) => {
  if (WINDOW[n]) return WINDOW[n]
  const m = n.match(/^(five_hour|seven_day)_(.*)$/)
  if (m) return `${WINDOW[m[1]]}, riêng ${m[2]}`
  const min = +n.match(/^(\d+)m$/)?.[1]
  return !min ? n : min >= 2880 ? `${Math.round(min / 1440)} ngày` : min >= 120 ? `${Math.round(min / 60)} giờ` : `${min} phút`
}
export const left = (w) => Math.max(0, Math.floor(100 - w.used_percent))

export const open = (m) => !['merged', 'rejected', 'cancelled'].includes(m.status)
export const missionState = (m) => {
  if (m.undone) return { text: 'Đã hoàn tác', color: 'var(--dim)' }
  if (m.paused && ['running', 'wrapping_up'].includes(m.status)) return { text: 'Đang tạm dừng', color: 'var(--dim)' }
  if (m.status === 'in_review' && m.changes_requested) return { text: 'Đội đang sửa theo góp ý', color: 'var(--run)' }
  return MISSION[m.status]
}

const IMAGE = /\.(png|jpe?g|gif|webp|svg|avif|bmp|ico)$/i
/** How a result file can be shown. */
export const fileKind = (p) =>
  IMAGE.test(p) ? 'image'
  : /\.html?$/i.test(p) ? 'web'
  : /\.pdf$/i.test(p) ? 'pdf'
  : /\.(md|markdown)$/i.test(p) ? 'doc'
  : /\.(csv|tsv)$/i.test(p) ? 'table'
  : /\.(mp4|webm|mov)$/i.test(p) ? 'video'
  : /\.(mp3|wav|ogg|m4a|flac)$/i.test(p) ? 'audio'
  : /\.(docx?|xlsx?|pptx?|odt|ods|odp|zip|7z|rar|gz|exe|dmg)$/i.test(p) ? 'other'
  : /\.txt$/i.test(p) ? 'text'
  : 'code'

/** Rows of a comma or tab separated file, with quoted fields. */
export function rows(text, sep) {
  const out = [[]]
  let cell = ''
  let quoted = false
  for (let i = 0; i < text.length && out.length < 400; i++) {
    const c = text[i]
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') cell += text[++i]
      else if (c === '"') quoted = false
      else cell += c
    } else if (c === '"') quoted = true
    else if (c === sep) out.at(-1).push(cell) && (cell = '')
    else if (c === '\n') {
      out.at(-1).push(cell.replace(/\r$/, ''))
      out.push([])
      cell = ''
    } else cell += c
  }
  if (cell) out.at(-1).push(cell)
  return out.filter((r) => r.length)
}

export function span(ms) {
  const s = Math.max(0, Math.round(ms / 1000))
  if (s < 60) return `${s} giây`
  const m = Math.floor(s / 60)
  if (m < 60) return m < 10 && s % 60 ? `${m} phút ${s % 60} giây` : `${m} phút`
  return `${Math.floor(m / 60)} giờ ${m % 60} phút`
}
export const count = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(n >= 1e4 ? 0 : 1)}k` : `${n ?? 0}`)
export function ago(t, now) {
  const s = (now - new Date(t)) / 1000
  if (s < 60) return 'vừa xong'
  if (s < 3600) return `${Math.floor(s / 60)} phút trước`
  if (s < 86400) return `${Math.floor(s / 3600)} giờ trước`
  return s < 86400 * 7 ? `${Math.floor(s / 86400)} ngày trước` : new Date(t).toLocaleDateString('vi')
}
export const size = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : n >= 1e6 ? `${Math.round(n / 1e6)} MB` : `${Math.max(1, Math.round(n / 1e3))} KB`)
export function clock(t) {
  const d = new Date(t)
  const day = d.toDateString() === new Date().toDateString() ? '' : `${d.getDate()}/${d.getMonth() + 1} `
  return `${day}${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

export function parseDiff(text) {
  const files = []
  let f, h
  let a = 0
  let b = 0
  for (const l of (text ?? '').split('\n')) {
    if (l.startsWith('diff --git ')) {
      const m = l.match(/^diff --git a\/(.*) b\/(.*)$/)
      f = { path: m?.[2] ?? l, status: 'M', add: 0, del: 0, hunks: [], binary: false }
      h = null
      files.push(f)
    } else if (!f) continue
    else if (l.startsWith('@@')) {
      const m = l.match(/^@@+ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@+(.*)$/)
      a = +(m?.[1] ?? 0)
      b = +(m?.[2] ?? 0)
      h = { at: m?.[3]?.trim() ?? '', lines: [] }
      f.hunks.push(h)
    } else if (!h) {
      if (l.startsWith('new file')) f.status = 'A'
      else if (l.startsWith('deleted file')) f.status = 'D'
      else if (l.startsWith('rename to ')) f.status = 'R'
      else if (l.startsWith('Binary files')) f.binary = true
    } else if (l[0] === '+') {
      h.lines.push({ t: '+', b: b++, s: l.slice(1) })
      f.add++
    } else if (l[0] === '-') {
      h.lines.push({ t: '-', a: a++, s: l.slice(1) })
      f.del++
    } else if (l[0] === ' ') h.lines.push({ t: ' ', a: a++, b: b++, s: l.slice(1) })
  }
  return files
}
