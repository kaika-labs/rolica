<script>
  /** Keys and settings that something from the store asks for. */
  let { needs, values = $bindable({}), had = [] } = $props()
</script>

{#each needs as n (n.name)}
  <label class="f">{n.about || n.name}{n.required ? '' : ' (không bắt buộc)'}
    <input class="field" type={n.secret ? 'password' : 'text'} autocomplete="off" bind:value={values[n.name]} placeholder={had.includes(n.name) ? 'Đã có, để trống để giữ nguyên' : n.default || n.name} />
  </label>
{/each}
