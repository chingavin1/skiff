<script>
  let { title, data, fmtSize, fmtTime, onOpen, onSelect } = $props();
</script>

<section class="pane">
  <div class="pane-head">
    <b>{title}</b>
    <span class="path" title={data.path}>{data.path || '—'}</span>
    {#if data.loading}<span class="loading">…</span>{/if}
  </div>
  <div class="cols"><span>Name</span><span>Size</span><span>Modified</span></div>
  <div class="rows">
    {#each data.entries as e, i}
      <div
        class="row"
        class:sel={i === data.sel}
        onclick={() => onSelect(i)}
        ondblclick={() => onOpen(e)}
      >
        <span class="n">{e.isDir ? '📁' : '📄'} {e.name}</span>
        <span class="s">{e.isDir ? '—' : fmtSize(e.size)}</span>
        <span class="d">{fmtTime(e.modifiedMs)}</span>
      </div>
    {/each}
    {#if !data.entries.length && !data.loading}
      <div class="empty">{title === 'Remote' && !data.path ? 'Connect to a server to browse.' : 'Empty folder'}</div>
    {/if}
  </div>
</section>

<style>
  .pane-head .path { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pane-head .loading { color: var(--muted-foreground, #888); }
  .rows .empty { padding: 18px 14px; color: var(--muted-foreground, #888); font-size: 12px; }
</style>