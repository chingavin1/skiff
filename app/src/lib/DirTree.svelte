<script>
  // Lazy-loading directory tree shown above a pane. Click a folder to
  // navigate that pane there; the arrow toggles expansion. The current path
  // is auto-revealed (ancestors expand as needed).
  let { rootPath, rootLabel, currentPath, listFn, onNavigate, enabled = true } = $props();

  let open = $state(true);
  let root = $state(null);

  function join(base, name) {
    if (!base || base === '.' || base === '/') return name;
    return base.replace(/\/+$/, '') + '/' + name;
  }
  function norm(p) {
    return p.replace(/\/+$/, '');
  }

  async function loadChildren(node) {
    if (!node || node.loaded || node.loading || !enabled) return;
    node.loading = true;
    try {
      const entries = await listFn(node.path);
      node.children = entries
        .filter((e) => e.isDir)
        .map((e) => ({
          path: join(node.path, e.name),
          name: e.name,
          expanded: false,
          loading: false,
          loaded: false,
          children: [],
        }));
      node.loaded = true;
    } catch {
      node.loaded = true; // don't hammer a failing path
    }
    node.loading = false;
  }

  async function toggle(node) {
    if (node.expanded) {
      node.expanded = false;
      return;
    }
    node.expanded = true;
    await loadChildren(node);
  }

  function clickNode(node) {
    onNavigate(node.path);
    if (!node.expanded) toggle(node);
  }

  // Expand + load every node along the way to `p`.
  async function reveal(p) {
    if (!root || !p) return;
    let node = root;
    let guard = 0;
    while (guard++ < 64) {
      if (!node.expanded) node.expanded = true;
      if (!node.loaded && !node.loading) await loadChildren(node);
      if (!node.loaded) return;
      const next = node.children.find((c) => p === c.path || p.startsWith(norm(c.path) + '/'));
      if (!next) return;
      node = next;
    }
  }

  function flatten(node, depth, out) {
    out.push({ node, depth });
    if (node.expanded && node.loaded) {
      for (const c of node.children) flatten(c, depth + 1, out);
    }
    return out;
  }

  let rows = $derived(root ? flatten(root, 0, []) : []);

  $effect(() => {
    // (Re)initialise whenever the root changes (connect / pane reset).
    root = { path: rootPath, name: rootLabel, expanded: true, loading: false, loaded: false, children: [] };
    loadChildren(root);
  });

  $effect(() => {
    if (root) reveal(currentPath);
  });
</script>

<div class="tree" class:collapsed={!open}>
  <div class="tree-head" onclick={() => (open = !open)}>
    <span class="tarrow">{open ? '▾' : '▸'}</span>
    <span class="thead-label">{rootLabel}</span>
    <span class="tree-path" title={currentPath}>{currentPath || '—'}</span>
  </div>
  {#if open}
    <div class="tree-body">
      {#each rows as { node, depth } (node.path)}
        <div
          class="tnode"
          class:cur={node.path === currentPath}
          style:padding-left={`${6 + depth * 14}px`}
          onclick={() => clickNode(node)}
        >
          <span
            class="texp"
            onclick={(e) => {
              e.stopPropagation();
              toggle(node);
            }}>{node.expanded ? '▾' : node.loading ? '…' : '▸'}</span
          >
          <span class="tname">📁 {node.name}</span>
        </div>
      {/each}
      {#if !rows.length}
        <div class="tempty">{enabled ? 'No subdirectories' : 'Not connected'}</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .tree {
    flex: none;
    max-height: 208px;
    display: flex;
    flex-direction: column;
    border-bottom: 0.5px solid var(--hairline, #333);
    background: var(--toolbar-bg, transparent);
  }
  .tree.collapsed { max-height: none; }
  .tree-head {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    font-size: 11.5px;
    color: var(--text-2, #999);
    cursor: pointer;
    user-select: none;
  }
  .thead-label { font-weight: 600; color: var(--text, #ddd); }
  .tree-path {
    flex: 1;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 10.5px;
    color: var(--text-2, #888);
  }
  .tree-body { overflow-y: auto; padding: 2px 0 6px; }
  .tnode {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 8px;
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
    color: var(--text, #ccc);
  }
  .tnode:hover { background: var(--sel, rgba(255, 255, 255, 0.08)); }
  .tnode.cur { background: var(--sel, rgba(10, 132, 255, 0.25)); }
  .texp {
    width: 14px;
    flex: none;
    text-align: center;
    color: var(--text-2, #888);
    font-size: 10px;
  }
  .tname { overflow: hidden; text-overflow: ellipsis; }
  .tempty { padding: 8px 12px; font-size: 11px; color: var(--text-2, #888); }
</style>