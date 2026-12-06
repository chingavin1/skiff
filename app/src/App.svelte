<script>
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import Pane from './lib/Pane.svelte';
  import DirTree from './lib/DirTree.svelte';

  let sessions = $state([]); // {id, kind}
  let activeId = $state(null);
  let connectOpen = $state(false);
  let connectErr = $state('');
  let form = $state({ protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '' });

  let local = $state({ path: '', entries: [], sel: -1, loading: false });
  let remote = $state({ path: '', entries: [], sel: -1, loading: false });
  let histLocal = $state([]);
  let histRemote = $state([]);

  let transfers = $state([]); // {key, name, dir, status, error}
  let queueOpen = $state(false);
  let status = $state('No connection — add a server to begin.');

  const active = $derived(sessions.find((s) => s.id === activeId) || null);

  let homeRoot = $state('');

  function fmtSize(n) {
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
    return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
  }
  function fmtTime(ms) {
    if (!ms) return '—';
    return new Date(ms).toLocaleString(undefined, {
      year: '2-digit', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit',
    });
  }
  function joinPath(base, name) {
    if (!base || base === '.' || base === '/') return name;
    return base.replace(/\/+$/, '') + '/' + name;
  }
  function parentPath(p) {
    const t = p.replace(/\/+$/, '');
    const i = t.lastIndexOf('/');
    if (i <= 0) return '.';
    return t.slice(0, i);
  }

  async function loadLocal(path) {
    local.loading = true;
    try {
      local.entries = await invoke('list_local', { path });
      local.path = path;
      local.sel = -1;
    } catch (e) {
      status = String(e);
    }
    local.loading = false;
  }

  async function loadRemote(path) {
    if (!activeId) return;
    remote.loading = true;
    try {
      remote.entries = await invoke('list_remote', { id: activeId, path });
      remote.path = path;
      remote.sel = -1;
    } catch (e) {
      status = String(e);
    }
    remote.loading = false;
  }

  async function refresh() {
    if (activeId) await loadRemote(remote.path || '.');
    if (local.path) await loadLocal(local.path);
  }

  async function connect() {
    connectErr = '';
    const id = form.label.trim() || `${form.protocol}://${form.host}`;
    try {
      await invoke('connect_session', {
        id,
        config: {
          protocol: form.protocol,
          host: form.host.trim(),
          port: form.port.trim() ? Number(form.port) : null,
          user: form.user.trim(),
          password: form.password || null,
          keyPath: form.keyPath.trim() || null,
        },
      });
      sessions = [...sessions, { id, kind: form.protocol.toUpperCase() }];
      activeId = id;
      connectOpen = false;
      form = { protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '' };
      histLocal = [];
      histRemote = [];
      const home = await invoke('home_dir');
      homeRoot = home;
      await loadLocal(home);
      await loadRemote('.');
      status = `Connected to ${id}`;
    } catch (e) {
      connectErr = String(e);
    }
  }

  async function disconnect() {
    if (!activeId) return;
    try { await invoke('disconnect_session', { id: activeId }); } catch { /* gone already */ }
    sessions = sessions.filter((s) => s.id !== activeId);
    activeId = null;
    remote = { path: '', entries: [], sel: -1, loading: false };
    status = 'Disconnected.';
  }

  function selectSession(id) {
    activeId = id;
    histRemote = [];
    loadRemote('.');
  }

  function openEntry(which, entry) {
    if (!entry.isDir) return;
    if (which === 'local') {
      histLocal = [...histLocal, local.path];
      loadLocal(joinPath(local.path, entry.name));
    } else {
      histRemote = [...histRemote, remote.path];
      loadRemote(joinPath(remote.path, entry.name));
    }
  }

  async function up(which) {
    if (which === 'local') {
      if (!histLocal.length && (local.path === '.' || local.path === '')) return;
      if (histLocal.length) {
        const prev = histLocal[histLocal.length - 1];
        histLocal = histLocal.slice(0, -1);
        await loadLocal(prev);
      } else {
        await loadLocal(parentPath(local.path));
      }
    } else {
      if (!histRemote.length && (remote.path === '.' || remote.path === '')) return;
      if (histRemote.length) {
        const prev = histRemote[histRemote.length - 1];
        histRemote = histRemote.slice(0, -1);
        await loadRemote(prev);
      } else {
        await loadRemote(parentPath(remote.path));
      }
    }
  }

  async function transfer(dir) {
    if (!active) return;
    const src = dir === 'up' ? local : remote;
    const e = src.entries[src.sel];
    if (!e) { status = 'Select a file first.'; return; }
    if (e.isDir) { status = 'Folders cannot be transferred (yet).'; return; }
    const key = Date.now() + Math.random();
    const t = { key, name: e.name, dir, status: 'running', error: '', pct: 0, bytes: 0, total: 0 };
    transfers = [...transfers, t];
    queueOpen = true;
    status = dir === 'up' ? `Uploading ${e.name}…` : `Downloading ${e.name}…`;
    try {
      if (dir === 'up') {
        await invoke('upload', { id: activeId, local: joinPath(local.path, e.name), remote: joinPath(remote.path, e.name) });
      } else {
        await invoke('download', { id: activeId, remote: joinPath(remote.path, e.name), local: joinPath(local.path, e.name) });
      }
      t.status = 'done';
      status = `${dir === 'up' ? 'Uploaded' : 'Downloaded'} ${e.name}`;
      await refresh();
    } catch (err) {
      t.status = 'error';
      t.error = String(err);
      status = `Transfer failed: ${err}`;
    }
    transfers = [...transfers];
  }

  async function mkdir(which) {
    const name = window.prompt('New folder name');
    if (!name) return;
    try {
      if (which === 'local') {
        await invoke('mkdir_local', { path: joinPath(local.path, name) });
        await loadLocal(local.path);
      } else {
        await invoke('mkdir_remote', { id: activeId, path: joinPath(remote.path, name) });
        await loadRemote(remote.path);
      }
      status = `Created folder ${name}`;
    } catch (e) { status = String(e); }
  }

  async function del(which) {
    const src = which === 'local' ? local : remote;
    const e = src.entries[src.sel];
    if (!e) { status = 'Select an item first.'; return; }
    if (!window.confirm(`Delete "${e.name}"?`)) return;
    try {
      if (which === 'local') {
        await invoke('remove_local', { path: e.path });
        await loadLocal(local.path);
      } else {
        await invoke('remove_remote', { id: activeId, path: joinPath(remote.path, e.name) });
        await loadRemote(remote.path);
      }
      status = `Deleted ${e.name}`;
    } catch (err) { status = String(err); }
  }

  async function rename(which) {
    const src = which === 'local' ? local : remote;
    const e = src.entries[src.sel];
    if (!e) { status = 'Select an item first.'; return; }
    const name = window.prompt('New name', e.name);
    if (!name || name === e.name) return;
    try {
      if (which === 'local') {
        await invoke('rename_local', { from: e.path, to: joinPath(local.path, name) });
        await loadLocal(local.path);
      } else {
        await invoke('rename_remote', { id: activeId, from: joinPath(remote.path, e.name), to: joinPath(remote.path, name) });
        await loadRemote(remote.path);
      }
      status = `Renamed to ${name}`;
    } catch (err) { status = String(err); }
  }
  $effect(() => {
    // Live transfer progress from the backend (throttled ~256 KiB ticks).
    const p = listen('transfer-progress', (ev) => {
      const { name, dir, bytes, total } = ev.payload;
      const t = transfers.find((t) => t.name === name && t.dir === dir && t.status === 'running');
      if (t) {
        t.pct = total > 0 ? Math.min(100, Math.round((bytes / total) * 100)) : 0;
        t.bytes = bytes;
        t.total = total;
        transfers = [...transfers];
      }
    });
    return () => {
      p.then((fn) => fn());
    };
  });
</script>

<div class="window">
  <div class="titlebar" data-tauri-drag-region>
    <span class="title" data-tauri-drag-region>Skiff{active ? ` — ${active.id}` : ''}</span>
    <button class="tbtn" title="Transfers" onclick={() => (queueOpen = !queueOpen)}>⇅</button>
  </div>

  <div class="body">
    <aside class="sidebar">
      <div class="side-h">Servers</div>
      {#each sessions as s (s.id)}
        <div class="side-item" class:active={s.id === activeId} onclick={() => selectSession(s.id)}>
          <span class="dot" style:background={s.kind === 'SFTP' ? '#28c840' : '#0a84ff'}></span>
          <span>{s.id}</span>
          <span class="kind">{s.kind}</span>
        </div>
      {/each}
      {#if !sessions.length}
        <div class="side-empty">No servers yet</div>
      {/if}
      <button class="side-add" onclick={() => (connectOpen = true)}>＋ New connection…</button>
      {#if active}
        <div class="side-h">Session</div>
        <button class="side-add" onclick={disconnect}>⏻ Disconnect {active.id}</button>
      {/if}
    </aside>

    <main class="main">
      <div class="toolbar">
        <button class="tbtn" title="Up (remote)" onclick={() => up('remote')}>↑</button>
        <button class="tbtn" title="Back (remote)" onclick={() => up('remote')}>‹</button>
        <button class="tbtn" title="Refresh" onclick={refresh}>⟳</button>
        <span class="crumbs">{remote.path || '—'}</span>
        <span class="spacer"></span>
        <button class="tbtn wide" title="Upload selected to remote" onclick={() => transfer('up')} disabled={!active}>⬆ Upload</button>
        <button class="tbtn wide" title="Download selected from remote" onclick={() => transfer('down')} disabled={!active}>⬇ Download</button>
        <button class="tbtn" title="New folder (local)" onclick={() => mkdir('local')}>＋</button>
        <button class="tbtn" title="New folder (remote)" onclick={() => mkdir('remote')} disabled={!active}>🗀</button>
        <button class="tbtn" title="Rename (local)" onclick={() => rename('local')}>✎</button>
        <button class="tbtn" title="Rename (remote)" onclick={() => rename('remote')} disabled={!active}>✎</button>
        <button class="tbtn danger" title="Delete (local)" onclick={() => del('local')}>✕</button>
        <button class="tbtn danger" title="Delete (remote)" onclick={() => del('remote')} disabled={!active}>✕</button>
      </div>

      <div class="panes">
        <div class="pane-col">
          <DirTree
            rootPath={homeRoot}
            rootLabel="Local"
            currentPath={local.path}
            enabled={!!homeRoot}
            listFn={(p) => invoke('list_local', { path: p })}
            onNavigate={(p) => {
              histLocal = [...histLocal, local.path];
              loadLocal(p);
            }}
          />
          <Pane
            title="Local"
            data={local}
            fmtSize={fmtSize}
            fmtTime={fmtTime}
            onOpen={(e) => openEntry('local', e)}
            onSelect={(i) => (local.sel = i)}
          />
        </div>
        <div class="splitter"></div>
        <div class="pane-col">
          <DirTree
            rootPath="."
            rootLabel={active ? active.id : 'Remote'}
            currentPath={remote.path}
            enabled={!!active}
            listFn={(p) => invoke('list_remote', { id: activeId, path: p })}
            onNavigate={(p) => {
              histRemote = [...histRemote, remote.path];
              loadRemote(p);
            }}
          />
          <Pane
            title={active ? `Remote · ${active.id}` : 'Remote'}
            data={remote}
            fmtSize={fmtSize}
            fmtTime={fmtTime}
            onOpen={(e) => openEntry('remote', e)}
            onSelect={(i) => (remote.sel = i)}
          />
        </div>
      </div>

      {#if queueOpen}
        <div class="queue">
          <div class="queue-head">Transfers <span class="count">{transfers.length}</span></div>
          {#each transfers as t (t.key)}
            <div class="qrow">
              <span>{t.name}</span>
              <span class="qdir">{t.dir === 'up' ? '↑ upload' : '↓ download'}</span>
              <span class="bar"><i style:width={t.pct + '%'}></i></span>
              <span class="qstate" class:err={t.status === 'error'}>
                {t.status === 'error' ? t.error : t.status === 'done' ? 'done' : `${t.pct}%`}
              </span>
            </div>
          {/each}
          {#if !transfers.length}
            <div class="qrow empty">No transfers yet</div>
          {/if}
        </div>
      {/if}

      <div class="status">
        <span>{remote.entries.length} remote items</span>
        <span>{transfers.filter((t) => t.status === 'running').length} transfers</span>
        <span class="spacer"></span>
        <span>{status}</span>
        <span class="badge">RC 0.1.0</span>
      </div>
    </main>
  </div>
</div>

{#if connectOpen}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) connectOpen = false; }}>
    <div class="modal">
      <h2>New connection</h2>
      <label>Protocol
        <select bind:value={form.protocol}>
          <option value="sftp">SFTP (SSH)</option>
          <option value="ftp">FTP</option>
        </select>
      </label>
      <label>Label (optional)
        <input type="text" bind:value={form.label} placeholder="my-nas" />
      </label>
      <label>Host
        <input type="text" bind:value={form.host} placeholder="192.168.1.10" />
      </label>
      <label>Port (optional — {form.protocol === 'sftp' ? '22' : '21'} by default)
        <input type="text" bind:value={form.port} />
      </label>
      <label>User
        <input type="text" bind:value={form.user} placeholder="anonymous" />
      </label>
      <label>Password (FTP anonymous: leave empty)
        <input type="password" bind:value={form.password} />
      </label>
      <label>SSH key path (SFTP, optional)
        <input type="text" bind:value={form.keyPath} placeholder="~/.ssh/id_ed25519" />
      </label>
      {#if connectErr}
        <div class="modal-err">{connectErr}</div>
      {/if}
      <div class="modal-actions">
        <button onclick={() => (connectOpen = false)}>Cancel</button>
        <button class="primary" onclick={connect} disabled={!form.host.trim() || !form.user.trim()}>Connect</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .spacer { flex: 1; }
  .side-empty { color: var(--muted-foreground, #888); font-size: 12px; padding: 6px 14px; }
  .side-add {
    display: block; width: calc(100% - 20px); margin: 6px 10px; padding: 7px 10px;
    background: transparent; border: 1px solid var(--border, #444); border-radius: 8px;
    color: inherit; font: inherit; font-size: 12px; cursor: pointer; text-align: left;
  }
  .side-add:hover { background: var(--accent, #333); }
  .tbtn.wide { width: auto; padding: 4px 10px; font-size: 12px; }
  .tbtn:disabled { opacity: 0.35; cursor: default; }
  .tbtn.danger:hover { color: #ff5f57; }
  .qstate { font-size: 11px; color: var(--muted-foreground, #888); }
  .qstate.err { color: #ff5f57; }
  .qrow.empty { color: var(--muted-foreground, #888); font-size: 12px; }
  .modal-backdrop {
    position: fixed; inset: 0; background: rgba(0,0,0,0.45);
    display: flex; align-items: center; justify-content: center; z-index: 50;
  }
  .modal {
    background: var(--card, #1e1e22); border: 1px solid var(--border, #444);
    border-radius: 14px; padding: 22px 24px; width: 380px; max-height: 86vh; overflow-y: auto;
    box-shadow: 0 18px 60px rgba(0,0,0,0.5);
  }
  .modal h2 { margin: 0 0 14px; font-size: 16px; }
  .modal label { display: block; font-size: 12px; margin-bottom: 10px; color: var(--muted-foreground, #aaa); }
  .modal input, .modal select {
    display: block; width: 100%; margin-top: 4px; padding: 7px 9px;
    background: var(--background, #141416); color: inherit;
    border: 1px solid var(--border, #444); border-radius: 8px; font: inherit; font-size: 13px;
  }
  .modal-err { color: #ff5f57; font-size: 12px; margin: 8px 0; white-space: pre-wrap; }
  .modal-actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 14px; }
  .modal-actions button {
    padding: 7px 16px; border-radius: 8px; border: 1px solid var(--border, #444);
    background: transparent; color: inherit; font: inherit; font-size: 13px; cursor: pointer;
  }
  .modal-actions button.primary { background: #0a84ff; border-color: #0a84ff; color: #fff; }
  .modal-actions button.primary:disabled { opacity: 0.4; cursor: default; }
</style>