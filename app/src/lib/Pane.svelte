<script>
  let { title, data } = $props();
  let sel = $state(-1);
</script>

<section class="pane">
  <div class="pane-head"><b>{title}</b><span>{data.path}</span></div>
  <div class="cols"><span>Name</span><span>Size</span><span>Modified</span></div>
  <div class="rows">
    {#each data.files as f, i}
      <div class="row" class:sel={i === sel} onclick={() => (sel = i)}>
        <span class="n">{f.dir ? '📁' : '📄'} {f.name}</span>
        <span class="s">{f.size}</span>
        <span class="d">{f.modified}</span>
      </div>
    {/each}
  </div>
</section>
