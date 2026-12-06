<script>
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import DirTree from './lib/DirTree.svelte';

  // ---------------------------------------------------------------- state

  let sessions = $state([]); // full SavedSession records from the backend
  let activeId = $state(null);
  let active = $derived(sessions.find((s) => s.id === activeId) || null);
  let connectOpen = $state(false);
  let connectErr = $state('');
  let form = $state({ protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', remember: true });
  let hostKeyPrompt = $state(null); // {host, port, fp}
  let status = $state('No connection — add a server to begin.');
  let homeDir = $state('');
  let homeRoot = $state('');

  function pane0() {
    return { path: '', entries: [], sel: [], lastIdx: -1, loading: false, sort: 'name', asc: true, showHidden: false };
  }
  let local = $state(pane0());
  let remote = $state(pane0());
  let histLocal = $state([]);
  let histRemote = $state([]);
  let focusPane = $state(null); // 'local' | 'remote'
  let pathDraft = $state({ local: '', remote: '' });

  // transfers
  let transfers = $state([]);
  let queueOpen = $state(true);
  let poolLimit = $state(2);
  let running = $state(0);

  // clipboard / context menu / conflict dialog
  let clipboard = $state(null); // {mode: 'copy'|'move', items: [{pane, path, name, isDir, size}]}
  let ctx = $state(null); // {x, y, pane, entry}
  let conflict = $state(null); // {files: [{name, dst}], resolve}
  let dragSide = $state(null);

  // log
  let logOpen = $state(false);
  let logLines = $state([]);
  let logPath = $state('');

  // ---------------------------------------------------------------- utils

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
  function fmtSpeed(bps) {
    if (!bps || bps <= 0) return '';
    return `${fmtSize(bps)}/s`;
  }
  function fmtEta(bytes, bps) {
    if (!bps || bps <= 0 || bytes <= 0) return '';
    const s = Math.round(bytes / bps);
    if (s < 60) return `${s}s`;
    if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
    return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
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
  function baseName(p) {
    const t = p.replace(/\/+$/, '');
    const i = t.lastIndexOf('/');
    return i < 0 ? t : t.slice(i + 1);
  }
  function norm(p) {
    return (p || '').replace(/\/{2,}/g, '/').replace(/\/+$/, '') || '.';
  }
  function uid() {
    return 't' + Date.now().toString(36) + Math.random().toString(36).slice(2, 7);
  }
  function fileIcon(name) {
    const ext = (name.split('.').pop() || '').toLowerCase();
    if (['png', 'jpg', 'jpeg', 'gif', 'svg', 'webp', 'ico', 'bmp'].includes(ext)) return '🖼';
    if (['mp4', 'mkv', 'mov', 'avi', 'webm'].includes(ext)) return '🎬';
    if (['mp3', 'flac', 'wav', 'ogg', 'm4a', 'aac'].includes(ext)) return '🎵';
    if (['zip', 'tar', 'gz', 'bz2', 'xz', '7z', 'rar'].includes(ext)) return '📦';
    if (['pdf', 'doc', 'docx', 'txt', 'md', 'rs', 'js', 'ts', 'py', 'json', 'toml', 'yml', 'yaml', 'sh'].includes(ext)) return '📄';
    return '📄';
  }
  function logLine(s) {
    logLines = [...logLines.slice(-499), `${new Date().toLocaleTimeString()}  ${s}`];
  }

  // ---------------------------------------------------------------- panes

  function view(p) {
    const v = p.entries.filter((e) => p.showHidden || !e.name.startsWith('.'));
    const dir = p.asc ? 1 : -1;
    v.sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      let c = 0;
      if (p.sort === 'size') c = a.size - b.size;
      else if (p.sort === 'date') c = (a.modifiedMs || 0) - (b.modifiedMs || 0);
      else c = a.name.localeCompare(b.name, undefined, { numeric: true });
      return c * dir;
    });
    return v;
  }
  function entryByPath(p, path) {
    return p.entries.find((e) => e.path === path) || null;
  }
  function selInfo(p) {
    const sel = p.entries.filter((e) => p.sel.includes(e.path));
    const size = sel.reduce((a, e) => a + (e.size || 0), 0);
    return { count: sel.length, size };
  }

  async function loadLocal(path, keepSel) {
    local.loading = true;
    try {
      local.entries = await invoke('list_local', { path });
      local.path = path;
      pathDraft.local = path;
      if (keepSel) local.sel = local.sel.filter((sp) => local.entries.some((e) => e.path === sp));
      else { local.sel = []; local.lastIdx = -1; }
    } catch (e) {
      status = String(e);
    }
    local.loading = false;
  }

  async function loadRemote(path, keepSel) {
    if (!activeId) return;
    remote.loading = true;
    try {
      remote.entries = await invoke('list_remote', { id: activeId, path });
      remote.path = path;
      pathDraft.remote = path;
      if (keepSel) remote.sel = remote.sel.filter((sp) => remote.entries.some((e) => e.path === sp));
      else { remote.sel = []; remote.lastIdx = -1; }
    } catch (e) {
      status = String(e);
    }
    remote.loading = false;
  }

  let refreshTimer = null;
  function scheduleRefresh() {
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(async () => {
      if (local.path) await loadLocal(local.path, true);
      if (activeId) await loadRemote(remote.path || '.', true);
    }, 700);
  }

  async function refreshAll() {
    if (activeId) await loadRemote(remote.path || '.', true);
    if (local.path) await loadLocal(local.path, true);
  }

  function rowClick(side, e, idx, evt) {
    focusPane = side;
    const p = side === 'local' ? local : remote;
    const list = view(p);
    const path = list[idx].path;
    const mod = evt.metaKey || evt.ctrlKey;
    if (evt.shiftKey && p.lastIdx >= 0) {
      const a = Math.min(p.lastIdx, idx);
      const b = Math.max(p.lastIdx, idx);
      const rng = list.slice(a, b + 1).map((x) => x.path);
      p.sel = mod ? [...new Set([...p.sel, ...rng])] : rng;
    } else if (mod) {
      p.sel = p.sel.includes(path) ? p.sel.filter((x) => x !== path) : [...p.sel, path];
      p.lastIdx = idx;
    } else {
      p.sel = [path];
      p.lastIdx = idx;
    }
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
      if (histLocal.length) {
        const prev = histLocal[histLocal.length - 1];
        histLocal = histLocal.slice(0, -1);
        await loadLocal(prev);
      } else if (local.path && local.path !== '/') {
        await loadLocal(parentPath(local.path));
      }
    } else {
      if (histRemote.length) {
        const prev = histRemote[histRemote.length - 1];
        histRemote = histRemote.slice(0, -1);
        await loadRemote(prev);
      } else if (remote.path && remote.path !== '/' && remote.path !== '.') {
        await loadRemote(parentPath(remote.path));
      }
    }
  }

  async function gotoPath(which, p) {
    const t = (p || '').trim();
    if (!t) return;
    if (which === 'local') {
      histLocal = [...histLocal, local.path];
      await loadLocal(t);
    } else {
      histRemote = [...histRemote, remote.path];
      await loadRemote(t);
    }
  }

  function toggleSort(side, key) {
    const p = side === 'local' ? local : remote;
    if (p.sort === key) p.asc = !p.asc;
    else { p.sort = key; p.asc = true; }
  }

  // ---------------------------------------------------------------- sessions

  async function activateSession(id, sess) {
    activeId = id;
    histLocal = [];
    histRemote = [];
    const home = homeDir || (homeDir = await invoke('home_dir'));
    homeRoot = home;
    await loadLocal(sess?.localDir || home);
    await loadRemote(sess?.startDir || '.');
  }

  function handleConnectError(e, host) {
    const msg = String(e);
    const unknown = msg.match(/HOSTKEY_UNKNOWN (\S+)/);
    if (unknown) {
      hostKeyPrompt = { host, port: null, fp: unknown[1] };
      return true;
    }
    const mismatch = msg.match(/HOSTKEY_MISMATCH (.*)/);
    if (mismatch) {
      connectErr =
        `SECURITY: the server's host key changed since you last connected.\n${mismatch[1]}\n` +
        `Refusing to connect. If the server was reinstalled, remove the entry for ${host} from the known_hosts file in Skiff's config folder.`;
      return true;
    }
    return false;
  }

  async function connect() {
    connectErr = '';
    const id = form.label.trim() || `${form.protocol}://${form.host}`;
    const host = form.host.trim();
    const port = form.port.trim() ? Number(form.port) : null;
    try {
      await invoke('connect_session', {
        id,
        config: {
          protocol: form.protocol,
          host,
          port,
          user: form.user.trim(),
          password: form.password || null,
          keyPath: form.keyPath.trim() || null,
          startDir: form.startDir.trim() || null,
          localDir: form.localDir.trim() || null,
        },
        remember: form.remember,
      });
    } catch (e) {
      if (handleConnectError(e, host)) return;
      connectErr = String(e);
      return;
    }
    connectOpen = false;
    form = { protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', remember: true };
    sessions = await invoke('list_sessions');
    const sess = sessions.find((s) => s.id === id) || null;
    await activateSession(id, sess);
    status = `Connected to ${id}`;
  }

  async function trustAndRetry() {
    const hp = hostKeyPrompt;
    hostKeyPrompt = null;
    try {
      await invoke('trust_host_key', { host: hp.host, port: hp.port, fingerprint: hp.fp });
    } catch (e) {
      status = String(e);
      return;
    }
    // retry the pending connect by re-invoking with the same form values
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
          startDir: form.startDir.trim() || null,
          localDir: form.localDir.trim() || null,
        },
        remember: form.remember,
      });
    } catch (e) {
      connectErr = String(e);
      return;
    }
    connectOpen = false;
    form = { protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', remember: true };
    sessions = await invoke('list_sessions');
    await activateSession(id, sessions.find((s) => s.id === id) || null);
    status = `Connected to ${id} (host key trusted)`;
  }

  async function connectSaved(id) {
    const sess = sessions.find((s) => s.id === id) || null;
    try {
      await invoke('connect_saved_session', { id, password: null });
    } catch (e) {
      const msg = String(e);
      if (handleConnectError(e, sess?.host || id)) return;
      if (/auth|password|login/i.test(msg)) {
        const pw = window.prompt(`Password for ${id}:`, '');
        if (pw === null) return;
        try {
          await invoke('connect_saved_session', { id, password: pw });
        } catch (e2) {
          if (handleConnectError(e2, sess?.host || id)) return;
          status = String(e2);
          return;
        }
      } else {
        status = msg;
        return;
      }
    }
    await activateSession(id, sess);
    status = `Connected to ${id}`;
  }

  async function deleteSaved(id) {
    if (!window.confirm(`Forget "${id}"? The saved connection and its keychain password will be deleted.`)) return;
    try {
      await invoke('delete_session', { id });
      sessions = sessions.filter((s) => s.id !== id);
      if (activeId === id) {
        try { await invoke('disconnect_session', { id }); } catch { /* gone already */ }
        activeId = null;
        remote = pane0();
      }
      status = `Forgot ${id}`;
    } catch (e) {
      status = String(e);
    }
  }

  async function disconnect() {
    if (!activeId) return;
    try { await invoke('disconnect_session', { id: activeId }); } catch { /* gone already */ }
    activeId = null;
    remote = pane0();
    status = 'Disconnected.';
  }

  // ---------------------------------------------------------------- ops

  async function mkdir(side) {
    const name = window.prompt('New folder name');
    if (!name) return;
    try {
      if (side === 'local') {
        await invoke('mkdir_local', { path: joinPath(local.path, name) });
        await loadLocal(local.path, true);
      } else {
        if (!activeId) return;
        await invoke('mkdir_remote', { id: activeId, path: joinPath(remote.path, name) });
        await loadRemote(remote.path || '.', true);
      }
      status = `Created folder ${name}`;
    } catch (e) { status = String(e); }
  }

  async function renameItem(side, entry) {
    const name = window.prompt('New name', entry.name);
    if (!name || name === entry.name) return;
    try {
      if (side === 'local') {
        await invoke('rename_local', { from: entry.path, to: joinPath(local.path, name) });
        await loadLocal(local.path, true);
      } else {
        await invoke('rename_remote', { id: activeId, from: entry.path, to: joinPath(remote.path, name) });
        await loadRemote(remote.path || '.', true);
      }
      status = `Renamed to ${name}`;
    } catch (e) { status = String(e); }
  }

  async function deleteItems(side, entriesArg) {
    const p = side === 'local' ? local : remote;
    const items = entriesArg || p.entries.filter((e) => p.sel.includes(e.path));
    if (!items.length) { status = 'Select an item first.'; return; }
    const dirs = items.filter((e) => e.isDir);
    const msg = dirs.length
      ? `Delete ${items.length} item(s), including ${dirs.length} folder(s) with their contents?`
      : `Delete ${items.length} item(s)?`;
    if (!window.confirm(msg)) return;
    let failed = 0;
    for (const e of items) {
      try {
        if (side === 'local') {
          await invoke('remove_local', { path: e.path, recursive: e.isDir });
        } else {
          await invoke('remove_remote', { id: activeId, path: e.path, recursive: e.isDir });
        }
      } catch (err) {
        failed++;
        logLine(`delete failed ${e.name}: ${err}`);
      }
    }
    await refreshAll();
    status = failed ? `${items.length - failed}/${items.length} deleted` : `Deleted ${items.length} item(s)`;
  }

  // ---------------------------------------------------------------- clipboard

  function setClipboard(mode, side) {
    const p = side === 'local' ? local : remote;
    const items = p.entries.filter((e) => p.sel.includes(e.path));
    if (!items.length) { status = 'Select an item first.'; return; }
    clipboard = { mode, fromSide: side, items: items.map((e) => ({ pane: side, path: e.path, name: e.name, isDir: e.isDir, size: e.size })) };
    status = `${items.length} item(s) ${mode === 'copy' ? 'copied' : 'cut'} — paste into the other pane`;
  }

  async function paste(side) {
    if (!clipboard) return;
    if (side === 'local' && !local.path) return;
    if (side === 'remote' && !activeId) { status = 'Connect to a server first.'; return; }
    await pasteItems(clipboard.items, clipboard.fromSide, side, clipboard.mode);
    if (clipboard.mode === 'move') {
      // sources are deleted by per-item after-hooks on success
    }
  }

  /// Expand folders into flat file items; returns [{src, rel, name, size}].
  async function expand(items, fromSide) {
    const out = [];
    for (const it of items) {
      if (!it.isDir) {
        out.push({ src: it.path, rel: it.name, name: it.name, size: it.size });
        continue;
      }
      let w;
      if (fromSide === 'local') {
        w = await invoke('walk_local', { root: it.path, maxItems: 5000 });
      } else {
        w = await invoke('walk_remote', { id: activeId, root: it.path, maxItems: 5000 });
      }
      for (const f of w) {
        if (f.isDir) continue;
        const rel = it.name + '/' + f.path.slice(it.path.length).replace(/^\/+/, '');
        out.push({ src: f.path, rel, name: baseName(f.path), size: f.size });
      }
    }
    return out;
  }

  async function pasteItems(items, fromSide, toSide, mode) {
    const target = toSide === 'local' ? local : remote;
    // What already exists at the destination?
    const dstSet = new Set();
    try {
      if (toSide === 'local') {
        const w = await invoke('walk_local', { root: target.path, maxItems: 5000 });
        w.forEach((x) => dstSet.add(norm(x.path)));
      } else {
        const w = await invoke('walk_remote', { id: activeId, root: target.path || '.', maxItems: 5000 });
        w.forEach((x) => dstSet.add(norm(x.path)));
      }
    } catch { /* destination unreadable — treat as empty */ }

    const flat = await expand(items, fromSide);
    if (!flat.length) { status = 'Nothing to transfer.'; return; }

    const list = [];
    const conflicts = [];
    for (const f of flat) {
      const dst = joinPath(target.path || '.', f.rel);
      const item = {
        id: uid(),
        kind: fromSide === 'local' ? 'up' : fromSide === 'remote' ? 'down' : toSide === 'local' ? 'copy-local' : 'rr',
        src: f.src,
        dst,
        name: f.name,
        size: f.size,
        total: f.size,
        bytes: 0,
        pct: 0,
        status: 'queued',
        resume: false,
        error: '',
        dirLabel: fromSide === 'local' ? 'up' : fromSide === 'remote' ? 'down' : 'copy',
        after: null,
      };
      if (mode === 'move') {
        const srcs = items; // delete the original items (not the expanded files)
        item.after = async () => {
          for (const s of srcs) {
            if (s.pane === 'local') await invoke('remove_local', { path: s.path, recursive: s.isDir });
            else await invoke('remove_remote', { id: activeId, path: s.path, recursive: s.isDir });
          }
        };
      }
      list.push(item);
      if (dstSet.has(norm(dst))) conflicts.push(item);
    }

    if (conflicts.length) {
      const action = await askConflict(conflicts.map((c) => ({ name: c.name, dst: c.dst })));
      if (action === 'cancel') return;
      if (action === 'skip') {
        const bad = new Set(conflicts.map((c) => c.dst));
        const kept = list.filter((x) => !bad.has(x.dst));
        if (!kept.length) { status = 'All transfers skipped.'; return; }
        enqueue(kept);
        return;
      }
      // overwrite: fresh transfers already truncate (resume=false)
    }
    enqueue(list);
  }

  function askConflict(files) {
    return new Promise((resolve) => {
      conflict = { files, resolve };
    });
  }

  // ---------------------------------------------------------------- transfer queue

  function enqueue(items) {
    transfers = [...transfers, ...items];
    queueOpen = true;
    pump();
  }

  function pump() {
    while (running < poolLimit) {
      const item = transfers.find((t) => t.status === 'queued');
      if (!item) break;
      running++;
      item.status = 'running';
      item.startedAt = Date.now();
      runItem(item).finally(() => {
        running--;
        pump();
      });
    }
    transfers = [...transfers];
  }

  async function runItem(item) {
    try {
      switch (item.kind) {
        case 'up':
          await invoke('upload', { id: activeId, local: item.src, remote: item.dst, transferId: item.id, resume: item.resume });
          break;
        case 'down':
          await invoke('download', { id: activeId, remote: item.src, local: item.dst, transferId: item.id, resume: item.resume });
          break;
        case 'copy-local':
          await invoke('copy_local', { from: item.src, to: item.dst });
          break;
        case 'rr': {
          // remote → remote: download to scratch, upload, clean up
          const tmp = await invoke('temp_dir');
          const tp = joinPath(tmp, item.name);
          try {
            await invoke('download', { id: activeId, remote: item.src, local: tp, transferId: item.id + ':d', resume: false });
            await invoke('upload', { id: activeId, local: tp, remote: item.dst, transferId: item.id + ':u', resume: false });
          } finally {
            try { await invoke('remove_local', { path: tp, recursive: false }); } catch { /* best effort */ }
          }
          break;
        }
        default:
          throw new Error(`unknown transfer kind: ${item.kind}`);
      }
      item.status = 'done';
      item.bytes = item.total;
      item.pct = 100;
      logLine(`done ${item.dirLabel} ${item.name} (${fmtSize(item.total)})`);
      if (item.after) {
        try { await item.after(); } catch (e) { logLine(`cleanup failed for ${item.name}: ${e}`); }
      }
      scheduleRefresh();
    } catch (e) {
      const msg = String(e);
      if (msg.includes('transfer cancelled')) {
        if (item.status !== 'paused' && item.status !== 'cancelled') {
          // cancelled externally or by pause(): keep it resumable
          item.status = 'paused';
          item.resume = true;
        }
      } else {
        item.status = 'error';
        item.error = msg;
        logLine(`error ${item.name}: ${msg}`);
      }
    }
  }

  async function pauseItem(t) {
    if (t.status !== 'running') return;
    t.status = 'paused';
    try { await invoke('cancel_transfer', { transferId: t.id }); } catch { /* already gone */ }
  }
  async function resumeItem(t) {
    if (!['paused', 'error', 'cancelled'].includes(t.status)) return;
    t.status = 'queued';
    t.resume = true;
    t.error = '';
    pump();
  }
  async function cancelItem(t) {
    if (t.status === 'running') {
      try { await invoke('cancel_transfer', { transferId: t.id }); } catch { /* already gone */ }
    }
    t.status = 'cancelled';
    t.resume = false;
  }
  function clearFinished() {
    transfers = transfers.filter((t) => ['running', 'queued', 'paused'].includes(t.status));
  }

  const totalSpeed = $derived(
    transfers.filter((t) => t.status === 'running').reduce((a, t) => a + (t.speed || 0), 0)
  );

  // ---------------------------------------------------------------- drag & drop

  function onDragStart(side, e, idx, evt) {
    const p = side === 'local' ? local : remote;
    const list = view(p);
    let chosen;
    if (p.sel.includes(list[idx].path)) {
      chosen = p.sel.map((sp) => entryByPath(p, sp)).filter(Boolean);
    } else {
      p.sel = [list[idx].path];
      p.lastIdx = idx;
      chosen = [list[idx]];
    }
    evt.dataTransfer.setData(
      'text/skiff',
      JSON.stringify({ side, items: chosen.map((x) => ({ pane: side, path: x.path, name: x.name, isDir: x.isDir, size: x.size })) })
    );
    evt.dataTransfer.effectAllowed = 'copyMove';
    dragSide = side;
  }
  function onDrop(side, evt) {
    evt.preventDefault();
    dragSide = null;
    try {
      const data = JSON.parse(evt.dataTransfer.getData('text/skiff'));
      if (data.side === side) return; // same-pane drag: not supported yet
      pasteItems(data.items, data.side, side, 'copy');
    } catch { /* not our drag */ }
  }

  // ---------------------------------------------------------------- context menu

  function openCtx(side, entry, x, y) {
    ctx = { x: Math.min(x, window.innerWidth - 190), y: Math.min(y, window.innerHeight - 260), pane: side, entry };
  }
  function closeCtx() { ctx = null; }
  function ctxAct(fn) {
    const c = ctx;
    closeCtx();
    if (c) fn(c);
  }

  // ---------------------------------------------------------------- keyboard

  function onKeydown(evt) {
    const tag = document.activeElement?.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;
    if (connectOpen || conflict || hostKeyPrompt) return;
    const side = focusPane || 'local';
    const p = side === 'local' ? local : remote;
    const list = view(p);
    const mod = evt.ctrlKey || evt.metaKey;
    switch (evt.key) {
      case 'F2':
        evt.preventDefault();
        if (p.sel.length === 1) renameItem(side, entryByPath(p, p.sel[0]));
        break;
      case 'F5':
        evt.preventDefault();
        setClipboard('copy', side);
        break;
      case 'F6':
        evt.preventDefault();
        setClipboard('move', side);
        break;
      case 'F7':
        evt.preventDefault();
        mkdir(side);
        break;
      case 'Delete':
        evt.preventDefault();
        deleteItems(side);
        break;
      case 'Enter': {
        evt.preventDefault();
        if (p.sel.length === 1) {
          const e = entryByPath(p, p.sel[0]);
          if (e.isDir) openEntry(side, e);
          else if (side === 'remote' && activeId) pasteItems([{ pane: 'remote', path: e.path, name: e.name, isDir: false, size: e.size }], 'remote', 'local', 'copy');
          else if (side === 'local') pasteItems([{ pane: 'local', path: e.path, name: e.name, isDir: false, size: e.size }], 'local', 'remote', 'copy');
        }
        break;
      }
      case 'Backspace':
        evt.preventDefault();
        up(side);
        break;
      case 'a':
        if (mod) { evt.preventDefault(); p.sel = list.map((x) => x.path); }
        break;
      case 'c':
        if (mod) { evt.preventDefault(); setClipboard('copy', side); }
        break;
      case 'x':
        if (mod) { evt.preventDefault(); setClipboard('move', side); }
        break;
      case 'v':
        if (mod) { evt.preventDefault(); paste(side); }
        break;
      case 'ArrowDown':
      case 'ArrowUp': {
        evt.preventDefault();
        if (!list.length) break;
        let next;
        if (p.lastIdx < 0) next = 0;
        else if (evt.key === 'ArrowDown') next = Math.min(list.length - 1, p.lastIdx + 1);
        else next = Math.max(0, p.lastIdx - 1);
        p.sel = [list[next].path];
        p.lastIdx = next;
        break;
      }
      case 'Escape':
        ctx = null;
        break;
      default:
        break;
    }
  }

  // ---------------------------------------------------------------- effects

  $effect(() => {
    const p = listen('transfer-progress', (ev) => {
      const { name, dir, bytes, total } = ev.payload;
      const t = transfers.find(
        (t) =>
          t.status === 'running' &&
          t.src === name &&
          ((dir === 'up' && (t.kind === 'up' || t.kind === 'rr')) ||
            (dir === 'down' && (t.kind === 'down' || t.kind === 'rr')))
      );
      if (!t) return;
      t.bytes = bytes;
      t.total = total;
      t.pct = total > 0 ? Math.min(100, Math.round((bytes / total) * 100)) : 0;
      const now = Date.now();
      if (t.lastT) {
        const dt = (now - t.lastT) / 1000;
        if (dt > 0.2) t.speed = (bytes - (t.lastB || 0)) / dt;
      }
      t.lastT = now;
      t.lastB = bytes;
      transfers = [...transfers];
    });
    return () => { p.then((fn) => fn()); };
  });

  $effect(() => {
    invoke('list_sessions').then((list) => { sessions = list; }).catch(() => {});
    invoke('home_dir').then((h) => { homeDir = h; }).catch(() => {});
    window.addEventListener('keydown', onKeydown);
    const closeMenu = () => closeCtx();
    window.addEventListener('mousedown', closeMenu);
    return () => {
      window.removeEventListener('keydown', onKeydown);
      window.removeEventListener('mousedown', closeMenu);
    };
  });
</script>

<div class="window">
  <div class="titlebar" data-tauri-drag-region>
    <span class="title" data-tauri-drag-region>Skiff{active ? ` — ${active.id}` : ''}</span>
    <button class="tbtn" title="Transfer log" onclick={() => (logOpen = !logOpen)}>📋</button>
    <button class="tbtn" title="Transfers" onclick={() => (queueOpen = !queueOpen)}>⇅</button>
  </div>

  <div class="body">
    <aside class="sidebar">
      <div class="side-h">Servers</div>
      {#each sessions as s (s.id)}
        <div class="side-item" class:active={s.id === activeId} onclick={() => connectSaved(s.id)}>
          <span class="dot" style:background={s.protocol === 'sftp' ? '#28c840' : '#0a84ff'}></span>
          <span>{s.id}</span>
          <span class="kind">{s.protocol.toUpperCase()}</span>
          <button class="side-del" title="Forget this connection" onclick={(e) => { e.stopPropagation(); deleteSaved(s.id); }}>✕</button>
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
          {@render paneBlock('local')}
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
          {@render paneBlock('remote')}
        </div>
      </div>

      {#if logOpen}
        <div class="queue log">
          <div class="queue-head">
            Transfer log
            <span class="spacer"></span>
            <button class="tbtn" onclick={async () => { try { logPath = await invoke('save_log', { contents: logLines.join('\n') }); status = `Log saved: ${logPath}`; } catch (e) { status = String(e); } }}>💾 Save</button>
            <button class="tbtn" onclick={() => (logLines = [])}>Clear</button>
            <button class="tbtn" onclick={() => (logOpen = false)}>✕</button>
          </div>
          <pre class="logpre">{logLines.join('\n') || 'No activity yet.'}{logPath ? `\nsaved to ${logPath}` : ''}</pre>
        </div>
      {/if}

      {#if queueOpen}
        <div class="queue">
          <div class="queue-head">
            Transfers <span class="count">{transfers.length}</span>
            <span class="spacer"></span>
            <label class="pool">Parallel
              <select bind:value={poolLimit} onchange={pump}>
                <option value={1}>1</option>
                <option value={2}>2</option>
                <option value={4}>4</option>
                <option value={8}>8</option>
              </select>
            </label>
            <button class="tbtn" title="Remove finished transfers" onclick={clearFinished}>Clear finished</button>
          </div>
          {#each transfers as t (t.id)}
            <div class="qrow">
              <span class="qname" title={t.src}>{t.dirLabel === 'up' ? '↑' : t.dirLabel === 'down' ? '↓' : '⇄'} {t.name}</span>
              <span class="bar"><i style:width={t.pct + '%'}></i></span>
              <span class="qmeta">
                {t.status === 'error' ? t.error : t.status === 'done' ? 'done' : t.status === 'paused' ? 'paused' : t.status === 'cancelled' ? 'cancelled' : t.status === 'queued' ? 'queued' : `${t.pct}%${t.speed ? ' · ' + fmtSpeed(t.speed) : ''}${t.total > t.bytes ? ' · ' + fmtEta(t.total - t.bytes, t.speed) : ''}`}
              </span>
              <span class="qbtns">
                {#if t.status === 'running'}
                  <button title="Pause" onclick={() => pauseItem(t)}>⏸</button>
                {/if}
                {#if ['paused', 'error', 'cancelled'].includes(t.status)}
                  <button title="Resume / retry" onclick={() => resumeItem(t)}>▶</button>
                {/if}
                {#if t.status === 'running' || t.status === 'paused'}
                  <button title="Cancel" onclick={() => cancelItem(t)}>✕</button>
                {/if}
              </span>
            </div>
          {/each}
          {#if !transfers.length}
            <div class="qrow empty">No transfers yet — drag files between panes, or use the buttons above a pane.</div>
          {/if}
        </div>
      {/if}

      <div class="status">
        {#if selInfo(local).count > 1}
          <span>{selInfo(local).count} selected ({fmtSize(selInfo(local).size)})</span>
        {/if}
        {#if selInfo(remote).count > 1}
          <span>{selInfo(remote).count} selected ({fmtSize(selInfo(remote).size)})</span>
        {/if}
        <span>{running} active{totalSpeed ? ` · ${fmtSpeed(totalSpeed)}` : ''}</span>
        <span class="spacer"></span>
        <span>{status}</span>
        <span class="badge">0.1.0-dev</span>
      </div>
    </main>
  </div>
</div>

{#snippet paneBlock(side)}
  {@const p = side === 'local' ? local : remote}
  {@const list = view(p)}
  <div class="pane">
    <div class="pane-head">
      <input
        class="pathbar"
        value={pathDraft[side]}
        oninput={(e) => (pathDraft[side] = e.currentTarget.value)}
        onkeydown={(e) => { if (e.key === 'Enter') gotoPath(side, pathDraft[side]); }}
        placeholder={side === 'local' ? 'path…' : 'remote path…'}
      />
      <button class="tbtn" title="Up" onclick={() => up(side)}>↑</button>
      <button class="tbtn" title="Refresh" onclick={() => (side === 'local' ? loadLocal(local.path, true) : loadRemote(remote.path || '.', true))}>⟳</button>
      <button class="tbtn" title="New folder (F7)" onclick={() => mkdir(side)}>＋</button>
      {#if side === 'local'}
        <button class="tbtn wide" title="Upload selected (F5→paste, or drag)" onclick={() => pasteItems(local.entries.filter((e) => local.sel.includes(e.path) && !e.isDir).map((e) => ({ pane: 'local', path: e.path, name: e.name, isDir: e.isDir, size: e.size })), 'local', 'remote', 'copy')} disabled={!active}>⬆ Upload</button>
      {:else}
        <button class="tbtn wide" title="Download selected" onclick={() => pasteItems(remote.entries.filter((e) => remote.sel.includes(e.path) && !e.isDir).map((e) => ({ pane: 'remote', path: e.path, name: e.name, isDir: e.isDir, size: e.size })), 'remote', 'local', 'copy')} disabled={!active}>⬇ Download</button>
      {/if}
      <span class="spacer"></span>
      <button class="tbtn sbtn" class:on={p.sort === 'name'} title="Sort by name" onclick={() => toggleSort(side, 'name')}>Name{p.sort === 'name' ? (p.asc ? '↑' : '↓') : ''}</button>
      <button class="tbtn sbtn" class:on={p.sort === 'size'} title="Sort by size" onclick={() => toggleSort(side, 'size')}>Size{p.sort === 'size' ? (p.asc ? '↑' : '↓') : ''}</button>
      <button class="tbtn sbtn" class:on={p.sort === 'date'} title="Sort by date" onclick={() => toggleSort(side, 'date')}>Date{p.sort === 'date' ? (p.asc ? '↑' : '↓') : ''}</button>
      <button class="tbtn" title={p.showHidden ? 'Hide hidden files' : 'Show hidden files'} onclick={() => (p.showHidden = !p.showHidden)}>{p.showHidden ? '👁' : '👁‍🗨'}</button>
    </div>
    <div
      class="rows"
      class:dropok={dragSide && dragSide !== side}
      tabindex="-1"
      onclick={() => (focusPane = side)}
      oncontextmenu={(evt) => {
        if (evt.target === evt.currentTarget) {
          evt.preventDefault();
          focusPane = side;
          openCtx(side, null, evt.clientX, evt.clientY);
        }
      }}
      ondragover={(evt) => { if (dragSide && dragSide !== side) { evt.preventDefault(); evt.dataTransfer.dropEffect = 'copy'; } }}
      ondragleave={() => {}}
      ondrop={(evt) => onDrop(side, evt)}
    >
      {#each list as e, i}
        <div
          class="row"
          class:sel={p.sel.includes(e.path)}
          draggable="true"
          onclick={(evt) => rowClick(side, e, i, evt)}
          ondblclick={() => openEntry(side, e)}
          oncontextmenu={(evt) => {
            evt.preventDefault();
            evt.stopPropagation();
            rowClick(side, e, i, { shiftKey: false, metaKey: false, ctrlKey: false });
            openCtx(side, e, evt.clientX, evt.clientY);
          }}
          ondragstart={(evt) => onDragStart(side, e, i, evt)}
          ondragend={() => (dragSide = null)}
        >
          <span class="ico">{e.isDir ? '🗀' : fileIcon(e.name)}</span>
          <span class="nm" title={e.path}>{e.name}</span>
          <span class="sz">{e.isDir ? '' : fmtSize(e.size)}</span>
          <span class="dt">{fmtTime(e.modifiedMs)}</span>
        </div>
      {/each}
      {#if p.loading}
        <div class="row empty">Loading…</div>
      {:else if !list.length}
        <div class="row empty">{side === 'remote' && !activeId ? 'Connect to a server to browse.' : 'Empty folder'}</div>
      {/if}
    </div>
    <div class="pane-foot">
      {list.length} items{p.sel.length ? ` · ${p.sel.length} selected` : ''}{clipboard ? ` · clipboard: ${clipboard.items.length} ${clipboard.mode}` : ''}
    </div>
  </div>
{/snippet}

{#if ctx}
  <div class="ctx" style:left={ctx.x + 'px'} style:top={ctx.y + 'px'}>
    {#if ctx.entry}
      {#if ctx.entry.isDir}
        <button onclick={() => ctxAct((c) => openEntry(c.pane, c.entry))}>Open</button>
      {/if}
      <button onclick={() => ctxAct((c) => pasteItems([c.entry], c.pane, c.pane === 'local' ? 'remote' : 'local', 'copy'))} disabled={!active}>
        {ctx.pane === 'remote' ? '⬇ Download' : '⬆ Upload'} to {ctx.pane === 'remote' ? 'Local' : 'Remote'}
      </button>
      <button onclick={() => ctxAct((c) => setClipboard('copy', c.pane))}>Copy (F5)</button>
      <button onclick={() => ctxAct((c) => setClipboard('move', c.pane))}>Move (F6)</button>
      <button onclick={() => ctxAct((c) => renameItem(c.pane, c.entry))}>Rename (F2)</button>
      <button class="danger" onclick={() => ctxAct((c) => deleteItems(c.pane, [c.entry]))}>Delete</button>
    {/if}
    <button onclick={() => ctxAct((c) => mkdir(c.pane))}>New folder… (F7)</button>
    <button disabled={!clipboard} onclick={() => ctxAct((c) => paste(c.pane))}>Paste (Ctrl+V)</button>
    <button onclick={() => ctxAct((c) => { const p = c.pane === 'local' ? local : remote; p.sel = view(p).map((x) => x.path); })}>Select all (Ctrl+A)</button>
    <button onclick={() => ctxAct(() => refreshAll())}>Refresh</button>
  </div>
{/if}

{#if hostKeyPrompt}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>Unknown host key</h2>
      <p class="modal-p">
        The server <b>{hostKeyPrompt.host}</b> is not in your trusted keys. This is the first
        time Skiff has connected to it — verify the fingerprint matches what the server
        operator expects, then trust it.
      </p>
      <code class="fp">SHA256:{hostKeyPrompt.fp.split(':').pop() || hostKeyPrompt.fp}</code>
      <div class="modal-actions">
        <button onclick={() => (hostKeyPrompt = null)}>Cancel</button>
        <button class="primary" onclick={trustAndRetry}>Trust and connect</button>
      </div>
    </div>
  </div>
{/if}

{#if conflict}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>Files already exist</h2>
      <p class="modal-p">{conflict.files.length} file(s) at the destination would be replaced:</p>
      <ul class="conflict-list">
        {#each conflict.files.slice(0, 12) as f}
          <li>{f.name}</li>
        {/each}
        {#if conflict.files.length > 12}
          <li>…and {conflict.files.length - 12} more</li>
        {/if}
      </ul>
      <div class="modal-actions">
        <button onclick={() => { const r = conflict.resolve; conflict = null; r('cancel'); }}>Cancel transfer</button>
        <button onclick={() => { const r = conflict.resolve; conflict = null; r('skip'); }}>Skip these</button>
        <button class="primary" onclick={() => { const r = conflict.resolve; conflict = null; r('overwrite'); }}>Overwrite all</button>
      </div>
    </div>
  </div>
{/if}

{#if connectOpen}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) connectOpen = false; }}>
    <div class="modal">
      <h2>New connection</h2>
      <label>Protocol
        <select bind:value={form.protocol}>
          <option value="sftp">SFTP (SSH)</option>
          <option value="ftp">FTP</option>
          <option value="webdav">WebDAV</option>
          <option value="smb">SMB2/3 (Windows, Samba)</option>
        </select>
      </label>
      <label>Label (optional)
        <input type="text" bind:value={form.label} placeholder="my-nas" />
      </label>
      <label>Host
        <input type="text" bind:value={form.host} placeholder="192.168.1.10" />
      </label>
      <label>Port (optional — {form.protocol === 'sftp' ? '22' : form.protocol === 'ftp' ? '21' : form.protocol === 'webdav' ? '80' : '445'} by default)
        <input type="text" bind:value={form.port} />
      </label>
      <label>User
        <input type="text" bind:value={form.user} placeholder="anonymous" />
      </label>
      <label>Password (FTP anonymous: leave empty)</label>
      <input type="password" bind:value={form.password} />
      <label>SSH key path (SFTP, optional)
        <input type="text" bind:value={form.keyPath} placeholder="~/.ssh/id_ed25519" />
      </label>
      <label>Start directory (remote, optional)
        <input type="text" bind:value={form.startDir} placeholder="/var/www" />
      </label>
      <label>Local folder (optional)
        <input type="text" bind:value={form.localDir} placeholder="~/Downloads" />
      </label>
      <label class="remember">
        <input type="checkbox" bind:checked={form.remember} />
        Remember this connection (password goes to the OS keychain)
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
  .side-item { cursor: pointer; }
  .side-del {
    border: none; background: none; color: var(--muted-foreground, #888);
    cursor: pointer; font-size: 11px; padding: 2px 5px; border-radius: 4px;
    opacity: 0; font-family: inherit; flex: none;
  }
  .side-item:hover .side-del { opacity: 1; }
  .side-del:hover { color: #ff5f57; background: var(--row-hover, rgba(255, 255, 255, 0.1)); }
  .remember { display: flex; align-items: center; gap: 8px; }
  .remember input { width: auto; margin: 0; flex: none; }
  .side-empty { color: var(--muted-foreground, #888); font-size: 12px; padding: 6px 14px; }
  .side-add {
    display: block; width: calc(100% - 20px); margin: 6px 10px; padding: 7px 10px;
    background: transparent; border: 1px solid var(--border, #444); border-radius: 8px;
    color: inherit; font: inherit; font-size: 12px; cursor: pointer; text-align: left;
  }
  .side-add:hover { background: var(--accent, #333); }
  .tbtn.wide { width: auto; padding: 4px 10px; font-size: 12px; }
  .tbtn:disabled { opacity: 0.35; cursor: default; }
  .tbtn.sbtn { font-size: 11px; padding: 3px 7px; }
  .tbtn.sbtn.on { color: #0a84ff; }

  .pane { display: flex; flex-direction: column; min-height: 0; flex: 1; }
  .pane-head {
    display: flex; align-items: center; gap: 4px; padding: 6px 8px;
    border-bottom: 1px solid var(--border, #333); flex-wrap: wrap;
  }
  .pathbar {
    flex: 1; min-width: 120px; padding: 4px 8px; font: inherit; font-size: 12px;
    background: var(--background, #141416); color: inherit;
    border: 1px solid var(--border, #444); border-radius: 6px;
  }
  .rows { flex: 1; overflow-y: auto; min-height: 120px; outline: none; }
  .rows.dropok { background: rgba(10, 132, 255, 0.07); outline: 1px dashed #0a84ff; outline-offset: -2px; }
  .row {
    display: flex; align-items: center; gap: 8px; padding: 4px 10px;
    font-size: 13px; cursor: default; user-select: none; border-radius: 6px; margin: 1px 4px;
  }
  .row:hover { background: var(--row-hover, rgba(255, 255, 255, 0.06)); }
  .row.sel { background: rgba(10, 132, 255, 0.25); }
  .row .ico { flex: none; font-size: 13px; }
  .row .nm { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row .sz { flex: none; width: 74px; text-align: right; font-size: 11px; color: var(--muted-foreground, #888); }
  .row .dt { flex: none; width: 118px; text-align: right; font-size: 11px; color: var(--muted-foreground, #888); }
  .row.empty { color: var(--muted-foreground, #888); font-size: 12px; justify-content: center; padding: 18px; }
  .pane-foot {
    padding: 4px 10px; font-size: 11px; color: var(--muted-foreground, #888);
    border-top: 1px solid var(--border, #333);
  }

  .qname { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; }
  .qmeta { font-size: 11px; color: var(--muted-foreground, #888); flex: none; max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .qbtns { display: flex; gap: 2px; flex: none; }
  .qbtns button {
    border: none; background: none; color: var(--muted-foreground, #999); cursor: pointer;
    font-size: 11px; padding: 2px 5px; border-radius: 4px; font-family: inherit;
  }
  .qbtns button:hover { color: inherit; background: var(--row-hover, rgba(255, 255, 255, 0.12)); }
  .pool { display: flex; align-items: center; gap: 5px; font-size: 11px; color: var(--muted-foreground, #888); }
  .pool select {
    font: inherit; font-size: 11px; padding: 2px 4px; border-radius: 5px;
    background: var(--background, #141416); color: inherit; border: 1px solid var(--border, #444);
  }
  .logpre {
    margin: 0; padding: 10px 12px; font-size: 11px; line-height: 1.5;
    max-height: 180px; overflow-y: auto; white-space: pre-wrap; word-break: break-all;
    color: var(--muted-foreground, #aaa);
  }

  .ctx {
    position: fixed; z-index: 60; min-width: 180px;
    background: var(--card, #1e1e22); border: 1px solid var(--border, #444);
    border-radius: 10px; padding: 5px; box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    display: flex; flex-direction: column;
  }
  .ctx button {
    border: none; background: none; color: inherit; font: inherit; font-size: 12px;
    text-align: left; padding: 6px 10px; border-radius: 6px; cursor: pointer;
  }
  .ctx button:hover:not(:disabled) { background: var(--accent, #333); }
  .ctx button:disabled { opacity: 0.35; cursor: default; }
  .ctx button.danger:hover { color: #ff5f57; }

  .modal-backdrop {
    position: fixed; inset: 0; background: rgba(0,0,0,0.45);
    display: flex; align-items: center; justify-content: center; z-index: 50;
  }
  .modal {
    background: var(--card, #1e1e22); border: 1px solid var(--border, #444);
    border-radius: 14px; padding: 22px 24px; width: 400px; max-height: 86vh; overflow-y: auto;
    box-shadow: 0 18px 60px rgba(0,0,0,0.5);
  }
  .modal h2 { margin: 0 0 14px; font-size: 16px; }
  .modal label { display: block; font-size: 12px; margin-bottom: 10px; color: var(--muted-foreground, #aaa); }
  .modal input, .modal select {
    display: block; width: 100%; margin-top: 4px; padding: 7px 9px;
    background: var(--background, #141416); color: inherit;
    border: 1px solid var(--border, #444); border-radius: 8px; font: inherit; font-size: 13px;
  }
  .modal input[type="password"] { margin-bottom: 6px; }
  .modal-p { font-size: 13px; line-height: 1.5; color: var(--muted-foreground, #bbb); margin: 0 0 10px; }
  .fp {
    display: block; font-size: 12px; padding: 8px 10px; margin: 8px 0;
    background: var(--background, #141416); border: 1px solid var(--border, #444); border-radius: 8px;
    word-break: break-all;
  }
  .conflict-list { margin: 0 0 8px; padding-left: 20px; font-size: 12px; color: var(--muted-foreground, #aaa); max-height: 160px; overflow-y: auto; }
  .modal-err { color: #ff5f57; font-size: 12px; margin: 8px 0; white-space: pre-wrap; }
  .modal-actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 14px; }
  .modal-actions button {
    padding: 7px 16px; border-radius: 8px; border: 1px solid var(--border, #444);
    background: transparent; color: inherit; font: inherit; font-size: 13px; cursor: pointer;
  }
  .modal-actions button.primary { background: #0a84ff; border-color: #0a84ff; color: #fff; }
  .modal-actions button.primary:disabled { opacity: 0.4; cursor: default; }
</style>
