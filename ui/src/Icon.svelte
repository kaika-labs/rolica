<script>
  let { name, size = 16 } = $props()
  const P = {
    leader: 'M12 3l2.6 5.6 6.1.7-4.5 4.2 1.2 6L12 16.500l-5.400 3 1.200-6L3.300 9.300l6.100-.7z',
    analyzer: 'M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13zM15.500 15.500L21 21',
    architect: 'M4 20h16M6 20V9l6-5 6 5v11M10 20v-6h4v6',
    dev: 'M8 7l-5 5 5 5M16 7l5 5-5 5M13.500 4.500l-3 15',
    qa: 'M9 3h6M10 3v6l-5.500 9.500A1.700 1.700 0 0 0 6 21h12a1.700 1.700 0 0 0 1.500-2.500L14 9V3M7.500 15h9',
    tqa: 'M12 3l8 3v6c0 4.500-3.300 7.700-8 9-4.700-1.300-8-4.500-8-9V6zM8.500 12l2.500 2.500 4.500-5',
    verifier: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM8 12.300l2.800 2.700L16 9.500',
    'doc-writer': 'M6 3h8l5 5v13H6zM14 3v5h5M9 13h7M9 17h5',
    'context-keeper': 'M5 4h11a3 3 0 0 1 3 3v13H8a3 3 0 0 1-3-3zM5 17a3 3 0 0 1 3-3h11M9 8h6',
    role: 'M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4.500 21c.6-4 3.700-6 7.500-6s6.900 2 7.500 6',
    you: 'M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4.500 21c.6-4 3.700-6 7.500-6s6.900 2 7.500 6',
    plus: 'M12 5v14M5 12h14',
    close: 'M6 6l12 12M18 6L6 18',
    check: 'M5 12.500l4.500 4.500L19 7.500',
    pause: 'M9 6v12M15 6v12',
    play: 'M8 5.500l10 6.500-10 6.500z',
    stop: 'M7 7h10v10H7z',
    send: 'M12 19V5M6 11l6-6 6 6',
    fit: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5',
    system: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 4.500v5M8 14.500v5',
    context: 'M5 4h11a3 3 0 0 1 3 3v13H8a3 3 0 0 1-3-3zM5 17a3 3 0 0 1 3-3h11',
    merge: 'M7 4v16M7 8c0 5 10 3 10 8M7 6.500a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM7 21.500a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM17 20a2 2 0 1 0 0-4 2 2 0 0 0 0 4z',
    more: 'M12 5v14M6 13l6 6 6-6',
    chevron: 'M9 6l6 6-6 6',
    warn: 'M12 4l9 16H3zM12 10v4.500M12 17.300v.2',
  }
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={P[name] ?? P.role} />
</svg>

<style>
  svg { flex: none; display: block; }
</style>
