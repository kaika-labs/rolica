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

export const HARNESS = {
  claude: { name: 'Claude Code', color: '#e58a66', mark: 'C' },
  codex: { name: 'Codex', color: '#8fd3b0', mark: 'X' },
  copilot: { name: 'GitHub Copilot', color: '#b99cf2', mark: 'P' },
  opencode: { name: 'OpenCode', color: '#d5cfc4', mark: 'O' },
  agy: { name: 'Antigravity', color: '#7fb2f5', mark: 'A' },
}
export const harness = (n) => HARNESS[n] ?? { name: n, color: '#9aa0a6', mark: (n ?? '?')[0]?.toUpperCase() }

export const TASK = {
  pending: { text: 'Đang chờ', color: 'var(--dim)' },
  running: { text: 'Đang làm', color: 'var(--run)' },
  integrating: { text: 'Đang gộp', color: 'var(--run)' },
  done: { text: 'Xong', color: 'var(--ok)' },
  blocked: { text: 'Bị vướng', color: 'var(--bad)' },
  cancelled: { text: 'Đã bỏ', color: 'var(--dim)' },
}
export const MISSION = {
  awaiting_approval: { text: 'Chờ bạn duyệt kế hoạch', color: 'var(--you)' },
  running: { text: 'Đang làm', color: 'var(--run)' },
  wrapping_up: { text: 'Đang kiểm tra lần cuối', color: 'var(--run)' },
  in_review: { text: 'Chờ bạn review', color: 'var(--you)' },
  merging: { text: 'Đang merge', color: 'var(--run)' },
  merged: { text: 'Đã merge', color: 'var(--ok)' },
  rejected: { text: 'Đã bỏ', color: 'var(--dim)' },
  cancelled: { text: 'Đã huỷ', color: 'var(--dim)' },
}
export const RUN = {
  running: { text: 'Đang chạy', color: 'var(--run)' },
  completed: { text: 'Hoàn tất', color: 'var(--ok)' },
  failed: { text: 'Lỗi', color: 'var(--bad)' },
  handed_off: { text: 'Đã bàn giao', color: 'var(--you)' },
  cancelled: { text: 'Đã dừng', color: 'var(--dim)' },
  interrupted: { text: 'Bị ngắt', color: 'var(--you)' },
}
export const ACCESS = { read: 'Chỉ đọc', verify: 'Chạy thử, không giữ thay đổi', write: 'Được sửa code' }
export const WINDOWS = { five_hour: '5 giờ', seven_day: '7 ngày' }

export const missionState = (m) => {
  if (m.paused && ['running', 'wrapping_up'].includes(m.status)) return { text: 'Tạm dừng', color: 'var(--dim)' }
  if (m.status === 'in_review' && m.changes_requested) return { text: 'Leader đang xử lý góp ý', color: 'var(--run)' }
  return MISSION[m.status]
}

export function span(ms) {
  const s = Math.max(0, Math.round(ms / 1000))
  if (s < 60) return `${s}s`
  const m = Math.floor(s / 60)
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, '0')}s`
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, '0')}m`
}
export const count = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(n >= 1e4 ? 0 : 1)}k` : `${n ?? 0}`)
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
