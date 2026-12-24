/** How the window looks. This belongs to the screen it is on, not to Rolica's settings. */
class Look {
  theme = $state(localStorage.getItem('theme') ?? 'auto')
  size = $state(localStorage.getItem('size') ?? 'm')
  /** How a mission is drawn: map | steps */
  shape = $state(localStorage.getItem('shape') ?? 'map')

  set(k, v) {
    this[k] = v
    localStorage.setItem(k, v)
    this.apply()
  }
  apply() {
    const r = document.documentElement
    if (this.theme === 'auto') delete r.dataset.theme
    else r.dataset.theme = this.theme
    r.dataset.size = this.size
  }
}
export const look = new Look()
