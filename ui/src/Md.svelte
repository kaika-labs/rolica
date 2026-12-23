<script>
  import { md } from './lib.js'
  let { text } = $props()
  let html = $derived(md(text))
</script>

<div class="md">{@html html}</div>
