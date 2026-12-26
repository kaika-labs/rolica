<script>
  import Icon from './Icon.svelte'
  import Md from './Md.svelte'
  import { tr } from './lang.svelte.js'
  import { fileKind, rows } from './lib.js'

  /** A result file as the user would see it. It comes from an address of its own without any rights here. */
  let { path, url } = $props()
  let kind = $derived(fileKind(path))
  let text = $state(null)
  let error = $state('')

  $effect(() => {
    const at = url
    text = null
    error = ''
    if (!['doc', 'table', 'text', 'code'].includes(kind)) return
    fetch(at).then(async (r) => {
      if (!r.ok) throw new Error(tr`This file could not be opened.`)
      const t = await r.text()
      if (at === url) text = t.length > 400000 ? `${t.slice(0, 400000)}\n…` : t
    }).catch((e) => (error = e.message))
  })
  let table = $derived(kind === 'table' && text != null ? rows(text, /\.tsv$/i.test(path) ? '\t' : (text.split('\n')[0].match(/;/g)?.length ?? 0) > (text.split('\n')[0].match(/,/g)?.length ?? 0) ? ';' : ',') : [])
</script>

{#if error}<p class="dim pad">{error}</p>
{:else if kind === 'image'}<div class="pic"><img src={url} alt={path} /></div>
{:else if kind === 'web'}<iframe src={url} title={path} sandbox="allow-scripts"></iframe>
{:else if kind === 'pdf'}<iframe src={url} title={path}></iframe>
{:else if kind === 'video'}<!-- svelte-ignore a11y_media_has_caption --><video src={url} controls></video>
{:else if kind === 'audio'}<div class="pad"><audio src={url} controls></audio></div>
{:else if kind === 'other'}
  <div class="none"><Icon name="file" size={44} /><p>{tr`This kind of file needs its own program.`}</p><a class="btn main" href="{url}?save" download><Icon name="save" size={18} />{tr`Save it to look at it`}</a></div>
{:else if text == null}<p class="dim pad">{tr`Opening…`}</p>
{:else if kind === 'doc'}<div class="paper"><Md {text} /></div>
{:else if kind === 'table'}
  <div class="grid"><table><thead><tr>{#each table[0] ?? [] as c}<th>{c}</th>{/each}</tr></thead><tbody>{#each table.slice(1) as r}<tr>{#each r as c}<td>{c}</td>{/each}</tr>{/each}</tbody></table></div>
{:else if kind === 'text'}<div class="paper pre">{text}</div>
{:else}<pre>{text}</pre>{/if}

<style>
  iframe { width: 100%; height: 100%; min-height: 60vh; border: 0; background: #fff; display: block; color-scheme: light; }
  .pic { display: grid; place-items: center; padding: 1.2rem; min-height: 14rem; background: repeating-conic-gradient(var(--raise) 0 25%, var(--panel) 0 50%) 0 0 / 20px 20px; }
  img { max-width: 100%; max-height: 72vh; }
  video { width: 100%; max-height: 72vh; background: #000; display: block; }
  audio { width: 100%; }
  .paper { max-width: 46rem; margin: 0 auto; padding: 2rem 2.2rem; font-size: 1.04rem; line-height: 1.7; overflow-wrap: anywhere; }
  .paper :global(h1) { font-size: 1.75rem; font-weight: 700; line-height: 1.3; margin: 0 0 1rem; }
  .paper :global(h2) { font-size: 1.3rem; margin-top: 1.8rem; }
  .paper :global(h3) { font-size: 1.1rem; margin-top: 1.3rem; }
  .pre { white-space: pre-wrap; }
  pre { margin: 0; padding: 1rem 1.2rem; overflow-x: auto; font-size: var(--tiny); line-height: 1.65; }
  .pad { padding: 1rem 1.2rem; }
  .none { display: grid; justify-items: center; gap: 1rem; padding: 3.5rem 1rem; color: var(--soft); text-align: center; }
  a { text-decoration: none; }
  .grid { overflow-x: auto; }
  table { border-collapse: collapse; min-width: 100%; font-size: 0.93rem; font-variant-numeric: tabular-nums; }
  th, td { border-bottom: 1px solid var(--line); border-right: 1px solid var(--line); padding: 0.4rem 0.8rem; text-align: left; white-space: nowrap; max-width: 24rem; overflow: hidden; text-overflow: ellipsis; }
  th { background: var(--raise); font-weight: 600; position: sticky; top: 0; }
</style>
