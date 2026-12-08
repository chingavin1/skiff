<script>
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import DirTree from './lib/DirTree.svelte';
  import { TABLES, LANGUAGES } from './i18n';

  // M7.4 i18n: reactive locale + tr() (falls back to English, then key).
  let locale = $state('en');
  function tr(key, vars) {
    const table = TABLES[locale] || TABLES.en;
    let out = table[key] ?? TABLES.en[key] ?? key;
    if (vars) {
      for (const [k, v] of Object.entries(vars)) out = out.split('{' + k + '}').join(v);
    }
    return out;
  }

  // ---------------------------------------------------------------- state

  let sessions = $state([]); // full SavedSession records from the backend
  let connectOpen = $state(false);
  let connectErr = $state('');
  // M4 settings window
  let settingsOpen = $state(false);
  let settings = $state(null);
  let settingsErr = $state('');

  async function openSettings() {
    accentPick = settings.accent || '#0a84ff';
    try {
      settings = await invoke('get_settings');
      settingsErr = '';
      settingsOpen = true;
    } catch (e) {
      settingsErr = String(e);
    }
  }

  let updateStatus = $state('');

  async function checkUpdates() {
    updateStatus = 'checking…';
    try {
      const r = await invoke('plugin:updater|check_update');
      updateStatus = r && r.version ? `Update available: ${r.version}` : 'You are up to date.';
    } catch (e) {
      updateStatus = `Check failed: ${String(e).slice(0, 90)}`;
    }
  }

  async function saveSettings() {
    try {
      await invoke('set_settings', {
        settings: {
          editor: settings.editor?.trim() || null,
          speedLimitKbps: settings.speedLimitKbps > 0 ? settings.speedLimitKbps : null,
          verifyDefault: !!settings.verifyDefault,
          backupBeforeEdit: settings.backupBeforeEdit !== false,
          masks: settings.masks?.trim() || null,
          notifyOnComplete: settings.notifyOnComplete !== false,
          defaultProxy: settings.defaultProxy?.trim() || null,
          accent: settings.accent || null,
          keymap: settings.keymap || {},
          showSyncBtn: settings.showSyncBtn !== false,
          showStatusBar: settings.showStatusBar !== false,
          language: settings.language || 'en',
        },
      });
      settingsOpen = false;
    } catch (e) {
      settingsErr = String(e);
    }
  }

  // --- M7.3 customization: accents, keymap, toolbar toggles --------------
  const DEFAULT_KEYS = {
    rename: 'F2', copy: 'F5', move: 'F6', mkdir: 'F7', delete: 'Delete',
    open: 'Enter', up: 'Backspace', connect: 'Mod+t', closeTab: 'Mod+w',
    find: 'Mod+f', compare: 'Mod+d', selectAll: 'Mod+a', cut: 'Mod+x', paste: 'Mod+v',
  };
  const KEY_ACTIONS = [
    { id: 'rename', label: 'Rename' }, { id: 'copy', label: 'Copy' },
    { id: 'move', label: 'Move (cut)' }, { id: 'mkdir', label: 'New folder' },
    { id: 'delete', label: 'Delete' }, { id: 'open', label: 'Open / download' },
    { id: 'up', label: 'Up directory' }, { id: 'connect', label: 'Connect' },
    { id: 'closeTab', label: 'Close tab' }, { id: 'find', label: 'Find panel' },
    { id: 'compare', label: 'Compare panels' }, { id: 'selectAll', label: 'Select all' },
    { id: 'cut', label: 'Cut' }, { id: 'paste', label: 'Paste' },
  ];
  const ACCENT_PRESETS = ['#0a84ff', '#bf5af2', '#30d158', '#ff9f0a', '#ff453a', '#64d2ff'];
  let accentPick = $state('#0a84ff');
  let recordingAction = $state(null);

  function accelOf(evt) {
    const parts = [];
    if (evt.ctrlKey || evt.metaKey) parts.push('Mod');
    if (evt.shiftKey) parts.push('Shift');
    if (evt.altKey) parts.push('Alt');
    let k = evt.key;
    if (k.length === 1) k = k.toLowerCase();
    parts.push(k);
    return parts.join('+');
  }
  function effectiveAccel(id) {
    return (settings.keymap && settings.keymap[id]) || DEFAULT_KEYS[id] || '—';
  }
  function applyAccent(v) {
    document.documentElement.style.setProperty('--accent', v || '#0a84ff');
  }
  function startRecording(id) {
    recordingAction = id;
    const h = (evt) => {
      evt.preventDefault();
      evt.stopPropagation();
      window.removeEventListener('keydown', h, true);
      if (evt.key !== 'Escape' && !['Control', 'Meta', 'Shift', 'Alt'].includes(evt.key)) {
        settings.keymap = { ...(settings.keymap || {}), [id]: accelOf(evt) };
      }
      recordingAction = null;
    };
    window.addEventListener('keydown', h, true);
  }
  function resetKey(id) {
    const km = { ...(settings.keymap || {}) };
    delete km[id];
    settings.keymap = km;
  }

  // Apply the saved accent once at startup (before the settings modal).
  $effect(() => {
    invoke('get_settings').then((s) => {
      settings = s;
      applyAccent(s.accent);
      locale = s.language || 'en';
    }).catch(() => {});
  });
  let form = $state({ protocol: 'sftp', label: '', host: '', proxy: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', mask: '', group: '', useAgent: false, ftpEncoding: '', remember: true, active: false, bucket: '', region: '', pathStyle: false });
  let hostKeyPrompt = $state(null); // {host, port, fp}
  let status = $state(tr('no_connection_add_a_server_to_begin'));
  let homeDir = $state('');
  let homeRoot = $state('');

  function pane0() {
    return { path: '', entries: [], sel: [], lastIdx: -1, loading: false, sort: 'name', asc: true, showHidden: false };
  }
  // Tabs: each owns a local+remote pane pair, its own navigation history,
  // and an optional connected session. The transfer queue stays global.
  function tab0(id) {
    return {
      id, sessionId: null, label: 'New tab', local: pane0(), remote: pane0(),
      histLocal: [], histRemote: [], pathDraft: { local: '', remote: '' },
      find: { open: false, pattern: '', mode: 'glob', running: false, searched: false, results: [], scanned: 0, matched: 0, truncated: false, cancelled: false, findId: null },
      compare: { open: false, rows: [], diffOnly: true, comparedAt: 0 },
    };
  }
  let tabs = $state([tab0('tab0')]);
  let activeTabId = $state('tab0');
  let tab = $derived(tabs.find((t) => t.id === activeTabId) || tabs[0]);
  let active = $derived(sessions.find((s) => s.id === tab.sessionId) || null);
  let focusPane = $state(null);

  // transfers
  let transfers = $state([]);
  let queueOpen = $state(true);
  let limitKbps = $state('');
  let verifyOn = $state(false);

  async function applyVerify() {
    try {
      await invoke('set_verify', { on: verifyOn });
      status = verifyOn ? 'SHA-256 verification on — transfers re-hash after completion' : 'SHA-256 verification off';
    } catch (e) {
      status = `Verification toggle failed: ${e}`;
    }
  }

  async function applyLimit() {
    try {
      // number inputs bind as number|null — normalize before parsing.
      const v = limitKbps == null ? '' : String(limitKbps).trim();
      await invoke('set_speed_limit', { kbps: v === '' ? null : Number(v) });
      status = v === '' ? 'Speed limit cleared' : `Speed limit: ${v} KB/s for all transfers`;
    } catch (e) {
      status = `Speed limit failed: ${e}`;
    }
  }
  let ql = $state(null); // {path, pane, dto, busy, err}
  let qlBlobUrl = null;

  async function loadQuickLook() {
    if (!ql) return;
    ql.busy = true;
    ql.err = null;
    if (qlBlobUrl) {
      URL.revokeObjectURL(qlBlobUrl);
      qlBlobUrl = null;
    }
    try {
      const dto =
        ql.pane === 'remote'
          ? await invoke('quick_look', { id: tab.sessionId, path: ql.path })
          : await invoke('quick_look_local', { path: ql.path });
      if (dto.kind === 'image' || dto.kind === 'pdf') {
        const bin = Uint8Array.from(atob(dto.data), (c) => c.charCodeAt(0));
        const mime = dto.kind === 'pdf' ? 'application/pdf' : dto.mime;
        qlBlobUrl = URL.createObjectURL(new Blob([bin], { type: mime }));
        dto.blobUrl = qlBlobUrl;
      }
      ql.dto = dto;
    } catch (e) {
      ql.err = String(e);
    }
    ql.busy = false;
  }

  let editing = $state(null); // M5.2 in-app editor: {path, tmp, text, dirty, busy, error, armDiscard}

  async function startEdit(entry) {
    try {
      const tmp = await invoke('edit_remote', { id: tab.sessionId, path: entry.path });
      const text = await invoke('read_edit_text', { path: tmp });
      editing = { path: entry.path, tmp, text, dirty: false, busy: false, error: '', armDiscard: false };
    } catch (e) {
      status = `Edit failed: ${e}`;
    }
  }

  // M5.4: open a remote file with the OS default application (temp copy,
  // no upload-back).
  async function openWith(entry) {
    try {
      const tmp = await invoke('open_with_remote', { id: tab.sessionId, path: entry.path });
      status = `Opened ${entry.path} with the system app (temp copy: ${tmp})`;
      logLine(`open-with ${entry.path} → ${tmp}`);
    } catch (e) {
      status = `Open failed: ${e}`;
    }
  }

  async function saveEdit() {
    if (!editing || editing.busy || editing.error) return;
    editing.busy = true;
    editing.error = '';
    try {
      await invoke('write_edit_text', { path: editing.tmp, contents: editing.text });
      await invoke('finish_edit', { id: tab.sessionId, path: editing.path, upload: true });
      status = `Edit uploaded: ${editing.path}`;
      logLine(`edit saved ${editing.path}`);
      editing = null;
      await loadRemote(tab.remote.path || '.', true);
    } catch (e) {
      // Conflict or upload failure: the edit session is consumed — keep the
      // buffer visible, disable Save, offer a fresh re-download.
      editing.busy = false;
      editing.error = String(e);
      editing.armDiscard = false;
    }
  }

  function discardOrArm() {
    if (!editing || editing.busy) return;
    if (editing.dirty && !editing.armDiscard) {
      editing.armDiscard = true;
      return;
    }
    finishEdit(false);
  }

  function closeEditor() {
    if (!editing || editing.busy) return;
    if (editing.error) {
      editing = null; // session + temp already consumed by finish_edit
      return;
    }
    if (editing.dirty && !editing.armDiscard) {
      editing.armDiscard = true;
      return;
    }
    finishEdit(false);
  }

  async function finishEdit(upload) {
    if (!editing) return;
    const { path } = editing;
    try {
      await invoke('finish_edit', { id: tab.sessionId, path, upload });
      editing = null;
      status = upload ? `Edit uploaded: ${path}` : `Edit discarded: ${path}`;
      if (upload) await loadRemote(tab.remote.path || '.', true);
    } catch (e) {
      editing = null;
      status = String(e);
    }
  }

  function openQuickLook(entry, pane) {
    ql = { path: entry.path, pane, dto: null, busy: true, err: null };
    loadQuickLook();
  }

  // Escape closes quick-look; arrow paging through the selection is a follow-up.
  $effect(() => {
    if (!ql) return;
    const h = (e) => {
      if (e.key === 'Escape') ql = null;
    };
    window.addEventListener('keydown', h);
    return () => window.removeEventListener('keydown', h);
  });

  let poolLimit = $state(2);
  let running = $state(0);

  // clipboard / context menu / conflict dialog
  let clipboard = $state(null); // {mode: 'copy'|'move', items: [{pane, path, name, isDir, size}]}
  let ctx = $state(null); // {x, y, pane, entry}
  let conflict = $state(null); // {files: [{name, dst}], resolve}
  let cmpApply = $state(null); // {copy, del, resolve} — compare apply confirmation
  let perm = $state(null); // {items, bits, uid, gid, busy} — permissions dialog
  let symLnk = $state(null); // {name, target, busy} — new symlink dialog
  let linkInfo = $state(null); // {name, target} — readlink result
  let bulkRen = $state(null); // {side, mode, pattern, replace, ci, prefix, start, pad, suffix, busy}

  /// Live preview for the bulk-rename dialog: regex find/replace or
  /// prefix+number+suffix (extension kept, numbers follow sort order).
  /// Collisions and invalid results are flagged and excluded from apply.
  const bulkRows = $derived.by(() => {
    const b = bulkRen;
    if (!b) return [];
    const pane = b.side === 'local' ? tab.local : tab.remote;
    const sel = view(pane).filter((e) => pane.sel.includes(e.path));
    const others = new Set(view(pane).filter((e) => !pane.sel.includes(e.path)).map((e) => e.name));
    const seen = new Set();
    return sel.map((e, i) => {
      let next = e.name;
      let problem = '';
      if (b.mode === 'regex') {
        if (b.pattern) {
          try {
            next = e.name.replace(new RegExp(b.pattern, b.ci ? 'gi' : 'g'), b.replace);
          } catch (err) {
            problem = `bad regex: ${err.message}`;
          }
        }
      } else {
        const dot = e.name.lastIndexOf('.');
        const ext = e.isDir || dot <= 0 ? '' : e.name.slice(dot);
        next = `${b.prefix}${String(b.start + i).padStart(b.pad, '0')}${b.suffix}${ext}`;
      }
      if (!problem && (!next || next.includes('/'))) problem = 'invalid name';
      if (!problem && seen.has(next)) problem = 'duplicate target';
      if (!problem && others.has(next)) problem = 'name collision';
      if (!problem && next === e.name) problem = 'unchanged';
      if (!problem) seen.add(next);
      return { entry: e, old: e.name, next, problem };
    });
  });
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
    const t = tab;
    t.local.loading = true;
    try {
      t.local.entries = await invoke('list_local', { path });
      t.local.path = path;
      t.pathDraft.local = path;
      if (keepSel) t.local.sel = t.local.sel.filter((sp) => t.local.entries.some((e) => e.path === sp));
      else { t.local.sel = []; t.local.lastIdx = -1; }
    } catch (e) {
      status = String(e);
    }
    t.local.loading = false;
  }

  async function loadRemote(path, keepSel) {
    const t = tab;
    if (!t.sessionId) return;
    t.remote.loading = true;
    try {
      t.remote.entries = await invoke('list_remote', { id: t.sessionId, path });
      t.remote.path = path;
      t.pathDraft.remote = path;
      if (keepSel) t.remote.sel = t.remote.sel.filter((sp) => t.remote.entries.some((e) => e.path === sp));
      else { t.remote.sel = []; t.remote.lastIdx = -1; }
    } catch (e) {
      status = String(e);
    }
    t.remote.loading = false;
  }

  let refreshTimer = null;
  function scheduleRefresh() {
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(async () => {
      if (tab.local.path) await loadLocal(tab.local.path, true);
      if (tab.sessionId) await loadRemote(tab.remote.path || '.', true);
    }, 700);
  }

  async function refreshAll() {
    if (tab.sessionId) await loadRemote(tab.remote.path || '.', true);
    if (tab.local.path) await loadLocal(tab.local.path, true);
  }

  function rowClick(side, e, idx, evt) {
    focusPane = side;
    const p = side === 'local' ? tab.local : tab.remote;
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
      tab.histLocal = [...tab.histLocal, tab.local.path];
      loadLocal(joinPath(tab.local.path, entry.name));
    } else {
      tab.histRemote = [...tab.histRemote, tab.remote.path];
      loadRemote(joinPath(tab.remote.path, entry.name));
    }
  }

  async function up(which) {
    if (which === 'local') {
      if (tab.histLocal.length) {
        const prev = tab.histLocal[tab.histLocal.length - 1];
        tab.histLocal = tab.histLocal.slice(0, -1);
        await loadLocal(prev);
      } else if (tab.local.path && tab.local.path !== '/') {
        await loadLocal(parentPath(tab.local.path));
      }
    } else {
      if (tab.histRemote.length) {
        const prev = tab.histRemote[tab.histRemote.length - 1];
        tab.histRemote = tab.histRemote.slice(0, -1);
        await loadRemote(prev);
      } else if (tab.remote.path && tab.remote.path !== '/' && tab.remote.path !== '.') {
        await loadRemote(parentPath(tab.remote.path));
      }
    }
  }

  async function gotoPath(which, p) {
    const t = (p || '').trim();
    if (!t) return;
    if (which === 'local') {
      tab.histLocal = [...tab.histLocal, tab.local.path];
      await loadLocal(t);
    } else {
      tab.histRemote = [...tab.histRemote, tab.remote.path];
      await loadRemote(t);
    }
  }

  function toggleSort(side, key) {
    const p = side === 'local' ? tab.local : tab.remote;
    if (p.sort === key) p.asc = !p.asc;
    else { p.sort = key; p.asc = true; }
  }

  // ---------------------------------------------------------------- sessions

  async function openTabForSession(id, sess) {
    let t = tabs.find((x) => x.sessionId === id);
    if (!t) {
      const empty = tabs.find((x) => !x.sessionId);
      if (empty) t = empty;
      else { t = tab0(uid()); tabs = [...tabs, t]; }
    }
    activeTabId = t.id;
    t.sessionId = id;
    t.label = id;
    focusPane = null;
    const home = homeDir || (homeDir = await invoke('home_dir'));
    homeRoot = home;
    await loadLocal(sess?.localDir || home);
    await loadRemote(sess?.startDir || '.');
  }

  async function switchTab(id) {
    if (id === activeTabId) return;
    activeTabId = id;
    focusPane = null;
    const t = tab;
    if (t.sessionId) await loadRemote(t.remote.path || '.', true);
    if (t.local.path) await loadLocal(t.local.path, true);
  }

  async function closeTab(id) {
    const idx = tabs.findIndex((x) => x.id === id);
    if (idx < 0) return;
    const t = tabs[idx];
    const stillOpen = tabs.some((x) => x.id !== id && x.sessionId && x.sessionId === t.sessionId);
    if (t.sessionId && !stillOpen) {
      try { await invoke('disconnect_session', { id: t.sessionId }); } catch { /* gone already */ }
    }
    tabs = tabs.filter((x) => x.id !== id);
    if (!tabs.length) tabs = [tab0(uid())];
    const wasActive = activeTabId === id;
    if (wasActive || !tabs.some((x) => x.id === activeTabId)) {
      activeTabId = tabs[Math.min(idx, tabs.length - 1)].id;
    }
    if (wasActive) {
      const nt = tab;
      if (nt.sessionId) await loadRemote(nt.remote.path || '.', true);
      if (nt.local.path) await loadLocal(nt.local.path, true);
    }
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

  // M7.1: apply a skiff:// activation — connect dialog pre-fill or local nav.
  function applySkiffIntent(intent) {
    if (!intent) return;
    if (intent.kind === 'connect') {
      form.protocol = intent.proto;
      form.host = intent.host || '';
      form.port = intent.port != null ? String(intent.port) : '';
      form.user = intent.user || '';
      form.startDir = intent.path || '';
      if (intent.label) form.label = intent.label;
      connectErr = '';
      connectOpen = true;
    } else if (intent.kind === 'local') {
      loadLocal(intent.path, false).catch(() => {});
    }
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
          mask: form.mask.trim() || null,
          group: form.group.trim() || null,
          use_agent: form.useAgent,
          ftp_encoding: form.ftpEncoding || null,
          localDir: form.localDir.trim() || null,
          active: form.active,
          proxy: form.proxy?.trim() || null,
          bucket: form.bucket.trim() || null,
          region: form.region.trim() || null,
          path_style: form.pathStyle,
        },
        remember: form.remember,
      });
    } catch (e) {
      if (handleConnectError(e, host)) return;
      connectErr = String(e);
      return;
    }
    connectOpen = false;
    form = { protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', mask: '', group: '', useAgent: false, ftpEncoding: '', remember: true, active: false, bucket: '', region: '', pathStyle: false };
    sessions = await invoke('list_sessions');
    const sess = sessions.find((s) => s.id === id) || null;
    await openTabForSession(id, sess);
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
          mask: form.mask.trim() || null,
          group: form.group.trim() || null,
          use_agent: form.useAgent,
          ftp_encoding: form.ftpEncoding || null,
          localDir: form.localDir.trim() || null,
          active: form.active,
          proxy: form.proxy?.trim() || null,
          bucket: form.bucket.trim() || null,
          region: form.region.trim() || null,
          path_style: form.pathStyle,
        },
        remember: form.remember,
      });
    } catch (e) {
      connectErr = String(e);
      return;
    }
    connectOpen = false;
    form = { protocol: 'sftp', label: '', host: '', port: '', user: '', password: '', keyPath: '', startDir: '', localDir: '', mask: '', group: '', useAgent: false, ftpEncoding: '', remember: true, active: false, bucket: '', region: '', pathStyle: false };
    sessions = await invoke('list_sessions');
    await openTabForSession(id, sessions.find((s) => s.id === id) || null);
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
    await openTabForSession(id, sess);
    status = `Connected to ${id}`;
  }

  async function deleteSaved(id) {
    if (!window.confirm(`Forget "${id}"? The saved connection and its keychain password will be deleted.`)) return;
    try {
      await invoke('delete_session', { id });
      sessions = sessions.filter((s) => s.id !== id);
      try { await invoke('disconnect_session', { id }); } catch { /* gone already */ }
      tabs = tabs.filter((t) => t.sessionId !== id);
      if (!tabs.length) tabs = [tab0(uid())];
      if (!tabs.some((t) => t.id === activeTabId)) activeTabId = tabs[0].id;
      status = `Forgot ${id}`;
    } catch (e) {
      status = String(e);
    }
  }

  async function disconnect() {
    const t = tab;
    if (!t.sessionId) return;
    try { await invoke('disconnect_session', { id: t.sessionId }); } catch { /* gone already */ }
    t.sessionId = null;
    t.label = 'New tab';
    t.remote = pane0();
    t.pathDraft.remote = '';
    status = tr('disconnected');
  }

  // ---------------------------------------------------------------- ops

  async function mkdir(side) {
    const name = window.prompt('New folder name');
    if (!name) return;
    try {
      if (side === 'local') {
        await invoke('mkdir_local', { path: joinPath(tab.local.path, name) });
        await loadLocal(tab.local.path, true);
      } else {
        if (!tab.sessionId) return;
        await invoke('mkdir_remote', { id: tab.sessionId, path: joinPath(tab.remote.path, name) });
        await loadRemote(tab.remote.path || '.', true);
      }
      status = `Created folder ${name}`;
    } catch (e) { status = String(e); }
  }

  async function renameItem(side, entry) {
    const name = window.prompt('New name', entry.name);
    if (!name || name === entry.name) return;
    try {
      if (side === 'local') {
        await invoke('rename_local', { from: entry.path, to: joinPath(tab.local.path, name) });
        await loadLocal(tab.local.path, true);
      } else {
        await invoke('rename_remote', { id: tab.sessionId, from: entry.path, to: joinPath(tab.remote.path, name) });
        await loadRemote(tab.remote.path || '.', true);
      }
      status = `Renamed to ${name}`;
    } catch (e) { status = String(e); }
  }

  async function deleteItems(side, entriesArg) {
    const p = side === 'local' ? tab.local : tab.remote;
    const items = entriesArg || p.entries.filter((e) => p.sel.includes(e.path));
    if (!items.length) { status = tr('select_an_item_first'); return; }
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
          await invoke('remove_remote', { id: tab.sessionId, path: e.path, recursive: e.isDir });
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
    const p = side === 'local' ? tab.local : tab.remote;
    const items = p.entries.filter((e) => p.sel.includes(e.path));
    if (!items.length) { status = tr('select_an_item_first'); return; }
    clipboard = { mode, fromSide: side, items: items.map((e) => ({ pane: side, path: e.path, name: e.name, isDir: e.isDir, size: e.size })) };
    status = `${items.length} item(s) ${mode === 'copy' ? 'copied' : 'cut'} — paste into the other pane`;
  }

  async function paste(side) {
    if (!clipboard) return;
    if (side === 'local' && !tab.local.path) return;
    if (side === 'remote' && !tab.sessionId) { status = tr('connect_to_a_server_first'); return; }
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
        w = await invoke('walk_remote', { id: tab.sessionId, root: it.path, maxItems: 5000 });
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
    const target = toSide === 'local' ? tab.local : tab.remote;
    // What already exists at the destination?
    const dstSet = new Set();
    try {
      if (toSide === 'local') {
        const w = await invoke('walk_local', { root: target.path, maxItems: 5000 });
        w.forEach((x) => dstSet.add(norm(x.path)));
      } else {
        const w = await invoke('walk_remote', { id: tab.sessionId, root: target.path || '.', maxItems: 5000 });
        w.forEach((x) => dstSet.add(norm(x.path)));
      }
    } catch { /* destination unreadable — treat as empty */ }

    const flat = await expand(items, fromSide);
    if (!flat.length) { status = tr('nothing_to_transfer'); return; }

    const list = [];
    const conflicts = [];
    for (const f of flat) {
      const dst = joinPath(target.path || '.', f.rel);
      const item = {
        id: uid(),
        sessionId: tab.sessionId,
        tabId: tab.id,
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
            else await invoke('remove_remote', { id: item.sessionId, path: s.path, recursive: s.isDir });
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
        if (!kept.length) { status = tr('all_transfers_skipped'); return; }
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

  // --- M6.5 queue persistence ---------------------------------------------
  // Unfinished transfers (queued/running/paused) are snapshotted to
  // queue.json every 2 s; on next start we offer to resume them.
  // Downloads resume where the server allows, uploads restart.
  let queueReady = $state(false);
  let restoreOffer = $state(null); // {items: [...]} while the banner shows
  let lastPersisted = '';

  function persistQueue() {
    if (!queueReady) return;
    const snap = transfers
      .filter((t) => ['queued', 'running', 'paused'].includes(t.status))
      .map((t) => ({ id: t.id, kind: t.kind, sessionId: t.sessionId, src: t.src, dst: t.dst, name: t.name, total: t.total || 0, resume: !!t.resume }));
    const json = JSON.stringify(snap);
    if (json === lastPersisted) return;
    lastPersisted = json;
    invoke('save_queue', { data: json }).catch(() => { lastPersisted = ''; });
  }

  $effect(() => {
    const iv = setInterval(persistQueue, 2000);
    return () => clearInterval(iv);
  });

  async function checkRestorableQueue() {
    try {
      const raw = await invoke('load_queue');
      if (raw && raw.trim()) {
        const items = JSON.parse(raw);
        if (Array.isArray(items) && items.length) restoreOffer = { items };
      }
    } catch {
      // unreadable/corrupt file — reset it so we never prompt again
      try { await invoke('save_queue', { data: '[]' }); } catch { /* ignore */ }
    } finally {
      queueReady = true;
    }
  }
  $effect(() => { checkRestorableQueue(); });

  async function acceptRestore() {
    const items = restoreOffer ? restoreOffer.items : [];
    restoreOffer = null;
    lastPersisted = '[]';
    try { await invoke('save_queue', { data: '[]' }); } catch { /* ignore */ }
    const rebuilt = items.map((it) => ({
      id: it.id, kind: it.kind, sessionId: it.sessionId, src: it.src, dst: it.dst,
      name: it.name, total: it.total || 0, pct: 0, bytes: 0, speed: 0,
      status: 'queued', resume: it.kind === 'down' ? true : !!it.resume,
      dirLabel: it.kind === 'up' ? 'up' : it.kind === 'down' ? 'down' : 'copy',
      after: null,
    }));
    if (rebuilt.length) enqueue(rebuilt);
  }

  async function dismissRestore() {
    restoreOffer = null;
    try { await invoke('save_queue', { data: '[]' }); } catch { /* ignore */ }
  }

  // --- M6.4 session organization -----------------------------------------
  // Sidebar groups: sessions keep their flat sessions.json order; groups
  // render in first-appearance order, ungrouped sessions first.
  let sessionGroups = $derived.by(() => {
    const groups = [];
    const byName = new Map();
    const ungrouped = [];
    for (const s of sessions) {
      const g = (s.group || '').trim();
      if (!g) { ungrouped.push(s); continue; }
      if (!byName.has(g)) {
        const entry = { name: g, items: [] };
        byName.set(g, entry);
        groups.push(entry);
      }
      byName.get(g).items.push(s);
    }
    return [{ name: null, items: ungrouped }, ...groups].filter((g) => g.items.length);
  });

  let dragSessionId = null;      // script-level: synthetic-event friendly
  let dragOverId = $state(null); // visual drop target

  function sessionDragStart(s) { dragSessionId = s.id; }
  function sessionDragOver(s, e) { e.preventDefault(); dragOverId = s.id; }
  function sessionDragEnd() { dragSessionId = null; dragOverId = null; }
  function sessionDrop(s, e) {
    e.preventDefault();
    const from = sessions.findIndex((x) => x.id === dragSessionId);
    const to = sessions.findIndex((x) => x.id === s.id);
    dragSessionId = null; dragOverId = null;
    if (from < 0 || to < 0 || from === to) return;
    const list = [...sessions];
    const [moved] = list.splice(from, 1);
    list.splice(to, 0, moved);
    sessions = list; // optimistic; backend confirms
    invoke('reorder_sessions', { ids: list.map((x) => x.id) }).catch(() => {});
  }

  // --- M6.6 speed sparkline -----------------------------------------------
  // Aggregate speed of running transfers, sampled every second, drawn on a
  // dependency-free canvas (90-sample window ≈ 90 s).
  let sparkCanvas = $state(null);
  const speedSamples = []; // plain array — redraws are manual, no reactivity

  function sampleSpeed() {
    const total = transfers.reduce((a, t) => a + (t.status === 'running' ? (t.speed || 0) : 0), 0);
    speedSamples.push(total);
    if (speedSamples.length > 90) speedSamples.shift();
    drawSpark();
  }

  function drawSpark() {
    const c = sparkCanvas;
    if (!c) return;
    const ctx = c.getContext('2d');
    if (!ctx) return;
    const w = c.width;
    const h = c.height;
    ctx.clearRect(0, 0, w, h);
    if (speedSamples.length < 2) return;
    const max = Math.max(...speedSamples, 1);
    ctx.beginPath();
    speedSamples.forEach((v, i) => {
      const x = (i / (speedSamples.length - 1)) * (w - 4) + 2;
      const y = h - 3 - (v / max) * (h - 8);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
    ctx.strokeStyle = (getComputedStyle(document.documentElement).getPropertyValue('--accent').trim() || '#0a84ff');
    ctx.lineWidth = 2;
    ctx.stroke();
  }

  $effect(() => {
    const iv = setInterval(sampleSpeed, 1000);
    return () => clearInterval(iv);
  });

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
          await invoke('upload', { id: item.sessionId, local: item.src, remote: item.dst, transferId: item.id, resume: item.resume });
          break;
        case 'down':
          await invoke('download', { id: item.sessionId, remote: item.src, local: item.dst, transferId: item.id, resume: item.resume });
          break;
        case 'copy-local':
          await invoke('copy_local', { from: item.src, to: item.dst });
          break;
        case 'rr': {
          // remote → remote: download to scratch, upload, clean up
          const tmp = await invoke('temp_dir');
          const tp = joinPath(tmp, item.name);
          try {
            await invoke('download', { id: item.sessionId, remote: item.src, local: tp, transferId: item.id + ':d', resume: false });
            await invoke('upload', { id: item.sessionId, local: tp, remote: item.dst, transferId: item.id + ':u', resume: false });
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
      // M6.6: completion notification (setting-gated; best effort).
      if (settings?.notifyOnComplete !== false) {
        const arrow = item.dirLabel === 'up' ? '↑' : item.dirLabel === 'down' ? '↓' : '⇄';
        invoke('notify_done', { title: 'Skiff transfer complete', body: `${arrow} ${item.name} (${fmtSize(item.total)})` }).catch(() => {});
      }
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

  // ---------------------------------------------------------------- remote find

  async function startFind() {
    const t = tab;
    if (!t.sessionId || t.find.running) return;
    const findId = uid();
    t.find = { ...t.find, open: true, running: true, searched: false, results: [], scanned: 0, matched: 0, truncated: false, cancelled: false, findId };
    try {
      const [items, truncated, scanned] = await invoke('remote_find', {
        findId,
        id: t.sessionId,
        root: t.remote.path || '.',
        pattern: t.find.pattern,
        mode: t.find.mode,
        maxResults: 2000,
      });
      // The tab may have been closed or switched away mid-search.
      const owner = tabs.find((x) => x.find.findId === findId);
      if (owner) {
        owner.find.running = false;
        owner.find.results = items;
        owner.find.truncated = truncated;
        owner.find.scanned = scanned;
        owner.find.searched = true;
      }
    } catch (e) {
      const owner = tabs.find((x) => x.find.findId === findId);
      if (owner) owner.find.running = false;
      status = String(e);
    }
  }

  async function cancelFind() {
    const t = tab;
    if (!t.find.findId) return;
    t.find.cancelled = true;
    try { await invoke('find_cancel', { findId: t.find.findId }); } catch { /* already finished */ }
  }

  async function revealFind(f) {
    const t = tab;
    if (!t.sessionId) return;
    await loadRemote(parentPath(f.path), false);
    const list = view(t.remote);
    t.remote.sel = [f.path];
    t.remote.lastIdx = list.findIndex((x) => x.path === f.path);
    status = `Revealed ${f.name}`;
  }

  // ---------------------------------------------------------------- compare

  /// Snapshot-diff the two current panes. Directories compare by existence
  /// (their size/mtime are meaningless); files by size + mtime (±2s).
  function runCompare() {
    const t = tab;
    if (!t.sessionId) {
      status = tr('connect_to_a_server_first');
      return;
    }
    const L = new Map(t.local.entries.map((e) => [e.name, e]));
    const R = new Map(t.remote.entries.map((e) => [e.name, e]));
    const names = [...new Set([...L.keys(), ...R.keys()])].sort((a, b) =>
      a.localeCompare(b, undefined, { numeric: true })
    );
    t.compare.rows = names.map((name) => {
      const l = L.get(name) || null;
      const r = R.get(name) || null;
      let st;
      if (l && r) {
        if (l.isDir || r.isDir) st = 'same';
        else if (l.size === r.size && Math.abs((l.modifiedMs || 0) - (r.modifiedMs || 0)) <= 2000) st = 'same';
        else st = 'differs';
      } else st = l ? 'left' : 'right';
      return { name, status: st, left: l, right: r };
    });
    t.compare.comparedAt = Date.now();
    const diff = t.compare.rows.filter((r) => r.status !== 'same').length;
    status = `Compared ${t.compare.rows.length} names — ${diff} differ`;
  }

  function askCompareApply(copy, del) {
    return new Promise((resolve) => {
      cmpApply = { copy, del, resolve };
    });
  }

  /// One-way apply: make the local pane match the remote one. Copies
  /// right→left (folders expand recursively, overwrites) and deletes
  /// left-only items. Explicit and destructive-by-design — NOT two-way sync.
  async function applyCompare() {
    const t = tab;
    if (!t.sessionId) return;
    const toCopy = t.compare.rows.filter((r) => r.status === 'differs' || r.status === 'right');
    const toDelete = t.compare.rows.filter((r) => r.status === 'left');
    if (!toCopy.length && !toDelete.length) {
      status = tr('nothing_to_apply_the_directories_already_match');
      return;
    }
    const ok = await askCompareApply(toCopy.length, toDelete.length);
    if (!ok) return;
    let delFailed = 0;
    for (const r of toDelete) {
      try {
        await invoke('remove_local', { path: r.left.path, recursive: r.left.isDir });
      } catch (e) {
        delFailed++;
        logLine(`compare delete failed ${r.name}: ${e}`);
      }
    }
    const flat = await expand(
      toCopy.map((r) => ({ pane: 'remote', path: r.right.path, name: r.name, isDir: r.right.isDir, size: r.right.size })),
      'remote'
    );
    const items = flat.map((f) => ({
      id: uid(),
      kind: 'down',
      sessionId: t.sessionId,
      tabId: t.id,
      src: f.src,
      dst: joinPath(t.local.path || '.', f.rel),
      name: f.name,
      size: f.size,
      total: f.size,
      bytes: 0,
      pct: 0,
      status: 'queued',
      resume: false,
      error: '',
      dirLabel: 'down',
      after: null,
    }));
    if (items.length) enqueue(items);
    await loadLocal(t.local.path || '.', true);
    status = `Applied: ${items.length} file(s) queued, ${toDelete.length - delFailed}/${toDelete.length} left-only deleted`;
    runCompare();
  }

  // --- M5.1 folder sync: compare rows -> core plan -> queue execution ---
  let syncOpen = $state(false);
  let syncMode = $state('twoWayUpdate');
  let syncPlan = $state(null);
  let syncBusy = $state(false);

  async function openSync() {
    if (!tab.sessionId) {
      status = tr('connect_to_a_server_first');
      return;
    }
    if (!tab.compare.rows.length) runCompare();
    syncPlan = null;
    syncOpen = true;
    await runSyncPlan();
  }

  async function runSyncPlan() {
    if (!tab.compare.rows.length) runCompare();
    const rows = tab.compare.rows;
    const left = rows
      .filter((r) => r.left)
      .map((r) => ({ rel: r.name, isDir: r.left.isDir, size: r.left.size || 0, modifiedMs: r.left.modifiedMs || 0 }));
    const right = rows
      .filter((r) => r.right)
      .map((r) => ({ rel: r.name, isDir: r.right.isDir, size: r.right.size || 0, modifiedMs: r.right.modifiedMs || 0 }));
    syncPlan = await invoke('make_sync_plan', { left, right, mode: syncMode });
  }

  function syncModeLabel() {
    return syncMode === 'mirrorLeftToRight'
      ? 'mirror →'
      : syncMode === 'mirrorRightToLeft'
        ? 'mirror ←'
        : 'two-way';
  }

  async function execSync() {
    const t = tab;
    const plan = syncPlan;
    if (!plan || !t.sessionId || syncBusy) return;
    if (plan.copies.length + plan.deletes.length === 0) {
      status = tr('nothing_to_sync_folders_already_match');
      syncOpen = false;
      return;
    }
    syncBusy = true;
    try {
      // M5.3: back up existing destinations before overwrite copies
      // (setting default ON; lazily read settings if never opened).
      let backupEnabled = true;
      if (!settings) {
        try {
          settings = await invoke('get_settings');
        } catch {
          /* keep default */
        }
      }
      if (settings) backupEnabled = settings.backupBeforeEdit !== false;
      // deletes first (mirror removes target-only entries), deepest-first
      let delFailed = 0;
      const dels = [...plan.deletes].sort((a, b) => b.rel.length - a.rel.length);
      for (const d of dels) {
        const row = t.compare.rows.find((r) => r.name === d.rel);
        try {
          if (d.side === 'left') {
            await invoke('remove_local', { path: row?.left?.path || d.rel, recursive: !!row?.left?.isDir });
          } else {
            await invoke('remove_remote', {
              id: t.sessionId,
              path: row?.right?.path || d.rel,
              recursive: !!row?.right?.isDir,
            });
          }
        } catch (e) {
          delFailed++;
          logLine(`sync delete failed ${d.rel}: ${e}`);
        }
      }
      // copies through the transfer queue (dirs expand recursively)
      const items = [];
      for (const c of plan.copies) {
        const row = t.compare.rows.find((r) => r.name === c.rel);
        const ent = c.from === 'left' ? row?.left : row?.right;
        if (!ent) {
          logLine(`sync copy skipped ${c.rel}: not in compare rows`);
          continue;
        }
        // M5.3: rename an existing destination aside before overwriting;
        // a failed backup skips the copy (never clobber without backup).
        const dstEnt = c.from === 'left' ? row?.right : row?.left;
        if (dstEnt && backupEnabled) {
          try {
            const bak = await invoke('backup_name_cmd', { name: dstEnt.name });
            const dir = dstEnt.path.slice(0, dstEnt.path.length - dstEnt.name.length);
            if (c.from === 'left') {
              await invoke('rename_remote', { id: t.sessionId, from: dstEnt.path, to: dir + bak });
            } else {
              await invoke('rename_local', { from: dstEnt.path, to: dir + bak });
            }
          } catch (e) {
            logLine(`sync backup failed for ${c.rel} — copy skipped (not overwritten): ${e}`);
            continue;
          }
        }
        const fromSide = c.from === 'left' ? 'local' : 'remote';
        const flat = await expand(
          [{ pane: fromSide, path: ent.path, name: row.name, isDir: ent.isDir, size: ent.size }],
          fromSide
        );
        for (const f of flat) {
          const up = c.from === 'left';
          items.push({
            id: uid(),
            kind: up ? 'up' : 'down',
            sessionId: t.sessionId,
            tabId: t.id,
            src: f.src,
            dst: joinPath(up ? t.remote.path || '.' : t.local.path || '.', f.rel),
            name: f.name,
            size: f.size,
            total: f.size,
            bytes: 0,
            pct: 0,
            status: 'queued',
            resume: false,
            error: '',
            dirLabel: up ? 'up' : 'down',
            after: null,
          });
        }
      }
      if (items.length) enqueue(items);
      syncOpen = false;
      await refreshAll();
      const delOk = dels.length - delFailed;
      status = `Sync (${syncModeLabel()}): ${items.length} file(s) queued, ${delOk}/${dels.length} deleted`;
      logLine(`sync ${syncModeLabel()}: queued ${items.length}, deleted ${delOk}/${dels.length}`);
    } finally {
      syncBusy = false;
    }
  }

  // ------------------------------------------------------------- permissions

  function modeToSym(mode, isDir) {
    if (!mode) return 'unknown';
    const rwx = (b) => ((b & 4) ? 'r' : '-') + ((b & 2) ? 'w' : '-') + ((b & 1) ? 'x' : '-');
    return (isDir ? 'd' : '-') + rwx((mode >> 6) & 7) + rwx((mode >> 3) & 7) + rwx(mode & 7);
  }

  /// Open the permissions dialog for the right-clicked entry — or the whole
  /// selection when it is part of one (bulk apply, per the plan).
  function openPerm(entry) {
    const t = tab;
    if (!t.sessionId || !entry) return;
    const sel = view(t.remote);
    const items = t.remote.sel.includes(entry.path)
      ? sel.filter((e) => t.remote.sel.includes(e.path))
      : [entry];
    perm = { items, bits: items[0]?.mode || 0o644, uid: '', gid: '', busy: false };
  }

  function togglePermBit(bit, on) {
    if (!perm) return;
    perm.bits = on ? perm.bits | (1 << bit) : perm.bits & ~(1 << bit);
  }

  async function applyPerm() {
    const t = tab;
    const p = perm;
    if (!p || p.busy || !t.sessionId) return;
    p.busy = true;
    let ok = 0;
    const fails = [];
    for (const it of p.items) {
      try {
        await invoke('remote_chmod', { id: t.sessionId, path: it.path, mode: p.bits });
        ok++;
      } catch (e) {
        fails.push(`${it.name}: ${e}`);
      }
    }
    if (active?.protocol === 'sftp' && (p.uid !== '' || p.gid !== '')) {
      const uid = p.uid === '' ? null : parseInt(p.uid, 10);
      const gid = p.gid === '' ? null : parseInt(p.gid, 10);
      for (const it of p.items) {
        try {
          await invoke('remote_chown', { id: t.sessionId, path: it.path, uid, gid });
        } catch (e) {
          fails.push(`chown ${it.name}: ${e}`);
        }
      }
    }
    p.busy = false;
    perm = null;
    await loadRemote(t.remote.path || '.', true);
    status = fails.length
      ? `Permissions: ${ok} ok, ${fails.length} failed — ${fails[0]}`
      : `Permissions updated on ${ok} item(s)`;
    if (t.compare.open) runCompare();
  }

  // ---------------------------------------------------------------- symlinks

  function openSymDlg() {
    symLnk = { name: '', target: '', busy: false };
  }

  async function createSymlink() {
    const t = tab;
    const s = symLnk;
    if (!s || s.busy || !t.sessionId) return;
    const name = s.name.trim();
    const target = s.target.trim();
    if (!name || !target) return;
    s.busy = true;
    try {
      await invoke('remote_symlink', {
        id: t.sessionId,
        target,
        linkpath: joinPath(t.remote.path || '.', name),
      });
      symLnk = null;
      await loadRemote(t.remote.path || '.', true);
      status = `Symlink ${name} → ${target} created`;
    } catch (e) {
      s.busy = false;
      status = `Symlink failed: ${e}`;
    }
  }

  async function showLinkTarget(entry) {
    const t = tab;
    if (!t.sessionId || !entry) return;
    try {
      const target = await invoke('remote_readlink', { id: t.sessionId, path: entry.path });
      linkInfo = { name: entry.name, target };
    } catch (e) {
      status = `readlink failed: ${e}`;
    }
  }

  // ------------------------------------------------------------- bulk rename

  function openBulkRename(side) {
    const p = side === 'local' ? tab.local : tab.remote;
    if (p.sel.length < 2) {
      status = tr('select_2_or_more_items_first');
      return;
    }
    bulkRen = { side, mode: 'regex', pattern: '', replace: '', ci: true, prefix: '', start: 1, pad: 2, suffix: '', busy: false };
  }

  async function applyBulkRename() {
    const b = bulkRen;
    if (!b || b.busy) return;
    const changes = bulkRows.filter((r) => !r.problem && r.next !== r.old);
    if (!changes.length) {
      status = tr('nothing_to_rename');
      return;
    }
    b.busy = true;
    let ok = 0;
    const fails = [];
    for (const r of changes) {
      const dir = b.side === 'local' ? tab.local.path : tab.remote.path || '.';
      try {
        if (b.side === 'local') {
          await invoke('rename_local', { from: r.entry.path, to: joinPath(dir, r.next) });
        } else {
          await invoke('rename_remote', { id: tab.sessionId, from: r.entry.path, to: joinPath(dir, r.next) });
        }
        ok++;
      } catch (e) {
        fails.push(`${r.old}: ${e}`);
      }
    }
    b.busy = false;
    bulkRen = null;
    if (b.side === 'local') await loadLocal(tab.local.path, true);
    else await loadRemote(tab.remote.path || '.', true);
    status = fails.length
      ? `Bulk rename: ${ok} ok, ${fails.length} failed — ${fails[0]}`
      : `Renamed ${ok} item(s)`;
  }

  const totalSpeed = $derived(
    transfers.filter((t) => t.status === 'running').reduce((a, t) => a + (t.speed || 0), 0)
  );

  // ---------------------------------------------------------------- drag & drop

  function onDragStart(side, e, idx, evt) {
    const p = side === 'local' ? tab.local : tab.remote;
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
    if (connectOpen || conflict || hostKeyPrompt || settingsOpen) return;
    const side = focusPane || 'local';
    const p = side === 'local' ? tab.local : tab.remote;
    const list = view(p);
    // M7.3: keymap-driven dispatch — custom bindings (Settings →
    // Keyboard shortcuts) override DEFAULT_KEYS; unbound keys fall through
    // to the switch below (arrows / Escape).
    const km = { ...DEFAULT_KEYS, ...(settings.keymap || {}) };
    const byAccel = {};
    for (const [act, accel] of Object.entries(km)) byAccel[accel] = act;
    const fns = {
      rename: () => { if (p.sel.length === 1) renameItem(side, entryByPath(p, p.sel[0])); },
      copy: () => setClipboard('copy', side),
      move: () => setClipboard('move', side),
      mkdir: () => mkdir(side),
      delete: () => deleteItems(side),
      open: () => {
        if (p.sel.length === 1) {
          const e = entryByPath(p, p.sel[0]);
          if (e.isDir) openEntry(side, e);
          else if (side === 'remote' && tab.sessionId) pasteItems([{ pane: 'remote', path: e.path, name: e.name, isDir: false, size: e.size }], 'remote', 'local', 'copy');
          else if (side === 'local') pasteItems([{ pane: 'local', path: e.path, name: e.name, isDir: false, size: e.size }], 'local', 'remote', 'copy');
        }
      },
      up: () => up(side),
      connect: () => { connectOpen = true; },
      closeTab: () => closeTab(activeTabId),
      find: () => { tab.find.open = !tab.find.open; },
      compare: () => { tab.compare.open = !tab.compare.open; if (tab.compare.open) runCompare(); },
      selectAll: () => { p.sel = list.map((x) => x.path); },
      cut: () => setClipboard('move', side),
      paste: () => paste(side),
    };
    const act = byAccel[accelOf(evt)];
    if (act && fns[act]) { evt.preventDefault(); fns[act](); return; }
    switch (evt.key) {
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

  // M7.1: skiff:// protocol activation — warm start pushes an event, cold
  // start parks the intent backend-side until the UI pulls it once mounted.
  $effect(() => {
    const p = listen('skiff-uri', (ev) => applySkiffIntent(ev.payload));
    return () => { p.then((un) => un()); };
  });
  $effect(() => {
    invoke('take_pending_uri')
      .then((intent) => { if (intent) applySkiffIntent(intent); })
      .catch(() => {});
  });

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
    const pr = listen('transfer-retry', (ev) => {
      const d = ev.payload;
      const t = transfers.find((x) => x.id === d.transferId);
      if (t) {
        t.retry = d.attempt;
        transfers = [...transfers];
      }
    });
    return () => {
      p.then((fn) => fn());
      pr.then((fn) => fn());
    };
  });

  $effect(() => {
    const p = listen('find-progress', (ev) => {
      const owner = tabs.find((x) => x.find && x.find.findId === ev.payload.findId);
      if (owner && owner.find.running) {
        owner.find.scanned = ev.payload.scanned;
        owner.find.matched = ev.payload.matched;
      }
    });
    return () => { p.then((fn) => fn()); };
  });

  $effect(() => {
    invoke('list_sessions').then((list) => { sessions = list; }).catch(() => {});
    invoke('home_dir').then((h) => { homeDir = h; homeRoot = h; const t0 = tabs[0]; if (t0 && !t0.local.path) loadLocal(h); }).catch(() => {});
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
    <span class="title" data-tauri-drag-region>
      <svg class="title-logo" viewBox="0 0 1024 1024" aria-hidden="true" focusable="false">
        <defs>
          <linearGradient id="tb-sea" x1="0" y1="0" x2="0.28" y2="1">
            <stop offset="0" stop-color="#0E2A52"/>
            <stop offset="0.55" stop-color="#0D3E80"/>
            <stop offset="1" stop-color="#12509E"/>
          </linearGradient>
          <radialGradient id="tb-glow" cx="0.5" cy="0.36" r="0.6">
            <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.09"/>
            <stop offset="1" stop-color="#FFFFFF" stop-opacity="0"/>
          </radialGradient>
        </defs>
        <rect width="1024" height="1024" rx="230" ry="230" fill="url(#tb-sea)"/>
        <rect width="1024" height="1024" rx="230" ry="230" fill="url(#tb-glow)"/>
        <path d="M 544 224 L 544 668 L 756 668 Q 688 420 544 224 Z" fill="#F7FAFF"/>
        <path d="M 472 344 L 472 668 L 268 668 Q 340 492 472 344 Z" fill="#F7FAFF"/>
        <path d="M 262 668 L 762 668 Q 780 668 774 685 L 706 779 Q 694 796 672 796 L 352 796 Q 330 796 318 779 L 250 685 Q 244 668 262 668 Z" fill="#F7FAFF"/>
        <path d="M 216 864 Q 290 830 364 864 T 512 864 T 660 864 T 808 864" fill="none" stroke="#63B4FF" stroke-width="40" stroke-linecap="round"/>
      </svg>
      Skiff{tab.sessionId ? ` — ${tab.label}` : ''}
    </span>
    <button class="tbtn" title={tr('transfer_log')} onclick={() => (logOpen = !logOpen)}>📋</button>
    <button class="tbtn" title={tr('transfers')} onclick={() => (queueOpen = !queueOpen)}>⇅</button>
  </div>

  <div class="body">
    <aside class="sidebar">
      <div class="side-h">{tr('servers')}</div>
      {#each sessionGroups as g (g.name || '__ungrouped__')}
        {#if g.name}<div class="side-group" title={tr('session_group')}>{g.name}</div>{/if}
        {#each g.items as s (s.id)}
          <div class="side-item" class:active={s.id === tab.sessionId} class:dragover={dragOverId === s.id}
            draggable="true"
            ondragstart={() => sessionDragStart(s)} ondragover={(e) => sessionDragOver(s, e)}
            ondragleave={() => { if (dragOverId === s.id) dragOverId = null; }}
            ondragend={sessionDragEnd} ondrop={(e) => sessionDrop(s, e)}
            onclick={() => connectSaved(s.id)}>
            <span class="dot" style:background={s.protocol === 'sftp' ? '#28c840' : s.protocol === 's3' ? '#ff9f0a' : 'var(--accent, #0a84ff)'}></span>
            <span>{s.id}</span>
            <span class="kind">{s.protocol.toUpperCase()}</span>
            <button class="side-del" title={tr('forget_this_connection')} onclick={(e) => { e.stopPropagation(); deleteSaved(s.id); }}>✕</button>
          </div>
        {/each}
      {/each}
      {#if !sessions.length}
        <div class="side-empty">{tr('no_servers_yet')}</div>
      {/if}
      <button class="side-add" onclick={() => (connectOpen = true)}>{tr('new_connection')}</button>
      {#if active}
        <div class="side-h">{tr('session')}</div>
        <button class="side-add" onclick={disconnect}>⏻ Disconnect {active.id}</button>
      {/if}
    </aside>

    <main class="main">
      <div class="tabbar">
        {#each tabs as t (t.id)}
          <div class="tab" class:on={t.id === activeTabId} onclick={() => switchTab(t.id)} title={t.sessionId ? t.sessionId : 'No session — Ctrl+T to connect'}>
            <span class="tlabel">{t.label}</span>
            <button class="tclose" title={tr('close_tab_ctrl_w')} onclick={(e) => { e.stopPropagation(); closeTab(t.id); }}>✕</button>
          </div>
        {/each}
        <button class="tnew" title={tr('new_connection_ctrl_t')} onclick={() => (connectOpen = true)}>＋</button>
        <button class="tnew" title={tr('settings')} onclick={openSettings}>⚙</button>
      </div>
      <div class="panes">
        <div class="pane-col">
          <DirTree
            rootPath={homeRoot}
            rootLabel="Local"
            currentPath={tab.local.path}
            enabled={!!homeRoot}
            listFn={(p) => invoke('list_local', { path: p })}
            onNavigate={(p) => {
              tab.histLocal = [...tab.histLocal, tab.local.path];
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
            currentPath={tab.remote.path}
            enabled={!!active}
            listFn={(p) => invoke('list_remote', { id: tab.sessionId, path: p })}
            onNavigate={(p) => {
              tab.histRemote = [...tab.histRemote, tab.remote.path];
              loadRemote(p);
            }}
          />
          {@render paneBlock('remote')}
        </div>
      </div>

      {#if logOpen}
        <div class="queue log">
          <div class="queue-head">{tr('transfer_log')}<span class="spacer"></span>
            <button class="tbtn" onclick={async () => { try { logPath = await invoke('save_log', { contents: logLines.join('\n') }); status = `Log saved: ${logPath}`; } catch (e) { status = String(e); } }}>{tr('save')}</button>
            <button class="tbtn" onclick={() => (logLines = [])}>{tr('clear')}</button>
            <button class="tbtn" onclick={() => (logOpen = false)}>✕</button>
          </div>
          <pre class="logpre">{logLines.join('\n') || 'No activity yet.'}{logPath ? `\nsaved to ${logPath}` : ''}</pre>
        </div>
      {/if}

      {#if queueOpen}
        <div class="queue">
          <div class="queue-head">{tr('transfers')}<span class="count">{transfers.length}</span>
            <canvas class="spark" width="320" height="64" bind:this={sparkCanvas} title={tr('aggregate_transfer_speed_last_90_s')}></canvas>
            <label class="pool" title={tr('global_speed_limit_for_all_transfers_kib_s')}>{tr('limit')}<input class="limin" type="number" min="0" step="any" placeholder={tr('off')} bind:value={limitKbps} onchange={applyLimit} />
            </label>
            <label class="pool" title={tr('re_hash_every_transfer_after_completion_sha_256_local_vs_remote_re_read')}>{tr('verify')}<input type="checkbox" bind:checked={verifyOn} onchange={applyVerify} />
            </label>
            <span class="spacer"></span>
            <label class="pool">{tr('parallel')}<select bind:value={poolLimit} onchange={pump}>
                <option value={1}>1</option>
                <option value={2}>2</option>
                <option value={4}>4</option>
                <option value={8}>8</option>
              </select>
            </label>
            <button class="tbtn" title={tr('remove_finished_transfers')} onclick={clearFinished}>{tr('clear_finished')}</button>
          </div>
          {#if restoreOffer}
            <div class="qrow">
              <span class="qname" title={tr('unfinished_transfers_from_your_last_session')}>⟲ {restoreOffer.items.length} unfinished transfer{restoreOffer.items.length === 1 ? '' : 's'} — downloads resume where possible, uploads restart</span>
              <span class="spacer"></span>
              <button class="tbtn" onclick={acceptRestore}>{tr('resume')}</button>
              <button class="tbtn" onclick={dismissRestore}>{tr('discard')}</button>
            </div>
          {/if}
          {#each transfers as t (t.id)}
            <div class="qrow">
              <span class="qname" title={t.src}>{t.dirLabel === 'up' ? '↑' : t.dirLabel === 'down' ? '↓' : '⇄'} {t.name}</span>
              <span class="bar"><i style:width={t.pct + '%'}></i></span>
              <span class="qmeta">
                {t.status === 'error' ? t.error : t.status === 'done' ? 'done' : t.status === 'paused' ? 'paused' : t.status === 'cancelled' ? 'cancelled' : t.status === 'queued' ? 'queued' : `${t.pct}%${t.speed ? ' · ' + fmtSpeed(t.speed) : ''}${t.total > t.bytes ? ' · ' + fmtEta(t.total - t.bytes, t.speed) : ''}`}
              </span>
              <span class="qbtns">
                {#if t.status === 'running'}
                  <button title={tr('pause')} onclick={() => pauseItem(t)}>⏸</button>
                {/if}
                {#if ['paused', 'error', 'cancelled'].includes(t.status)}
                  <button title={tr('resume_retry')} onclick={() => resumeItem(t)}>▶</button>
                {/if}
                {#if t.status === 'running' || t.status === 'paused'}
                  <button title={tr('cancel')} onclick={() => cancelItem(t)}>✕</button>
                {/if}
              </span>
            </div>
          {/each}
          {#if !transfers.length}
            <div class="qrow empty">{tr('no_transfers_yet_drag_files_between_panes_or_use_the_buttons_above_a_pane')}</div>
          {/if}
        </div>
      {/if}

      {#if tab.find.open}
        <div class="queue findpanel">
          <div class="queue-head">
            Find on {tab.label}
            <input
              class="findinput"
              type="text"
              placeholder={tab.find.mode === 'regex' ? 'regex on name + path (empty = everything)' : 'name glob — *.log, backup* (empty = everything)'}
              bind:value={tab.find.pattern}
              onkeydown={(e) => { if (e.key === 'Enter' && !tab.find.running) startFind(); }}
            />
            <select class="findmode" title={tr('match_mode')} bind:value={tab.find.mode}>
              <option value="glob">{tr('glob')}</option>
              <option value="regex">{tr('regex')}</option>
            </select>
            <button class="tbtn" disabled={tab.find.running || !tab.sessionId} onclick={startFind}>{tr('go')}</button>
            {#if tab.find.running}
              <button class="tbtn" onclick={cancelFind}>{tr('cancel')}</button>
            {:else}
              <button class="tbtn" onclick={() => (tab.find.open = false)}>✕</button>
            {/if}
          </div>
          <div class="findstatus">
            {#if tab.find.running}
              Scanning… {tab.find.scanned} directories, {tab.find.matched} matches so far
            {:else if tab.find.results.length}
              {tab.find.results.length} match(es){tab.find.truncated ? ' — truncated at the result cap' : ''}{tab.find.cancelled ? ' — cancelled, partial results' : ''}
            {:else if tab.find.searched}
              No matches under {tab.remote.path || '.'}.
            {:else}
              {#if tab.find.mode === 'regex'}
                Recursive regex search on the remote session — the pattern is tested against name AND path.
              {:else}
                Recursive name search on the remote session. Globs: * and ?, case-insensitive.
              {/if}
            {/if}
          </div>
          <div class="findrows">
            {#each tab.find.results as f (f.path)}
              <div class="qrow" title={f.path} ondblclick={() => revealFind(f)}>
                <span class="qname">{f.isDir ? '🗀' : fileIcon(f.name)} {f.name}</span>
                <span class="qmeta fpath">{f.path}</span>
                <span class="qmeta">{f.isDir ? '' : fmtSize(f.size)}</span>
                <span class="qmeta">{fmtTime(f.modifiedMs)}</span>
                <span class="qbtns"><button title={tr('reveal_in_remote_pane')} onclick={() => revealFind(f)}>{tr('pane')}</button></span>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      {#if tab.compare.open}
        <div class="queue cmppanel">
          <div class="queue-head">{tr('compare')}<span class="cmppaths" title={tr('local_pane_remote_pane')}>{tab.local.path || '—'} ⇄ {tab.remote.path || '.'}</span>
            <label class="pool"><input type="checkbox" bind:checked={tab.compare.diffOnly} />{tr('differences_only')}</label>
            <button class="tbtn" title={tr('re_run_the_comparison')} onclick={runCompare}>↻</button>
            <button class="tbtn wide" onclick={applyCompare} disabled={!tab.sessionId}>{tr('make_left_like_right')}</button>
            {#if settings?.showSyncBtn !== false}
            <button class="tbtn wide" onclick={openSync} disabled={!tab.sessionId}>{tr('synchronize')}</button>
            {/if}
            <button class="tbtn" onclick={() => (tab.compare.open = false)}>✕</button>
          </div>
          <div class="findstatus">{tr('directories_by_existence_files_by_size_mtime_2s_apply_copies_right_left_folders_expand_overwrites_and_deletes_left_only_items')}</div>
          <div class="findrows">
            {#each (tab.compare.diffOnly ? tab.compare.rows.filter((r) => r.status !== 'same') : tab.compare.rows) as r (r.name)}
              <div class="qrow" title="{r.left?.path || '—'} ⇄ {r.right?.path || '—'}">
                <span class="qname">{(r.left || r.right).isDir ? '🗀' : fileIcon(r.name)} {r.name}</span>
                <span class="cmpstat s-{r.status}">{r.status === 'same' ? 'same' : r.status === 'differs' ? 'differs' : r.status === 'left' ? 'local only' : 'remote only'}</span>
                <span class="qmeta">{r.left ? (r.left.isDir ? 'dir' : fmtSize(r.left.size)) : '—'}</span>
                <span class="qmeta">{r.right ? (r.right.isDir ? 'dir' : fmtSize(r.right.size)) : '—'}</span>
              </div>
            {/each}
            {#if !tab.compare.rows.length}
              <div class="qrow empty">{tr('press_to_compare_the_two_panes')}</div>
            {/if}
          </div>
        </div>
      {/if}

      <div class="status">
        {#if selInfo(tab.local).count > 1}
          <span>{selInfo(tab.local).count} selected ({fmtSize(selInfo(tab.local).size)})</span>
        {/if}
        {#if selInfo(tab.remote).count > 1}
          <span>{selInfo(tab.remote).count} selected ({fmtSize(selInfo(tab.remote).size)})</span>
        {/if}
        <span>{running} active{totalSpeed ? ` · ${fmtSpeed(totalSpeed)}` : ''}</span>
        <span class="spacer"></span>
        {#if settings?.showStatusBar !== false}
        <span>{status}</span>
        {/if}
        <span class="badge">{tr('0_1_0_dev')}</span>
      </div>
    </main>
  </div>
</div>

{#snippet paneBlock(side)}
  {@const p = side === 'local' ? tab.local : tab.remote}
  {@const list = view(p)}
  <div class="pane">
    <div class="pane-head">
      <input
        class="pathbar"
        value={tab.pathDraft[side]}
        oninput={(e) => (tab.pathDraft[side] = e.currentTarget.value)}
        onkeydown={(e) => { if (e.key === 'Enter') gotoPath(side, pathDraft[side]); }}
        placeholder={side === 'local' ? 'path…' : 'remote path…'}
      />
      <button class="tbtn" title={tr('up')} onclick={() => up(side)}>↑</button>
      <button class="tbtn" title={tr('refresh')} onclick={() => (side === 'local' ? loadLocal(tab.local.path, true) : loadRemote(tab.remote.path || '.', true))}>⟳</button>
      <button class="tbtn" title={tr('new_folder_f7_2')} onclick={() => mkdir(side)}>＋</button>
      {#if side === 'local'}
        <button class="tbtn wide" title={tr('upload_selected_f5_paste_or_drag')} onclick={() => pasteItems(tab.local.entries.filter((e) => tab.local.sel.includes(e.path) && !e.isDir).map((e) => ({ pane: 'local', path: e.path, name: e.name, isDir: e.isDir, size: e.size })), 'local', 'remote', 'copy')} disabled={!active}>{tr('upload')}</button>
      {:else}
        <button class="tbtn wide" title={tr('download_selected')} onclick={() => pasteItems(tab.remote.entries.filter((e) => tab.remote.sel.includes(e.path) && !e.isDir).map((e) => ({ pane: 'remote', path: e.path, name: e.name, isDir: e.isDir, size: e.size })), 'remote', 'local', 'copy')} disabled={!active}>{tr('download')}</button>
        <button class="tbtn" title={tr('find_on_this_server_ctrl_f')} onclick={() => (tab.find.open = !tab.find.open)}>🔍</button>
      {/if}
      <button class="tbtn" title={tr('compare_the_two_panes_ctrl_d')} onclick={() => { tab.compare.open = !tab.compare.open; if (tab.compare.open) runCompare(); }}>⇄</button>
      <span class="spacer"></span>
      <button class="tbtn sbtn" class:on={p.sort === 'name'} title={tr('sort_by_name')} onclick={() => toggleSort(side, 'name')}>Name{p.sort === 'name' ? (p.asc ? '↑' : '↓') : ''}</button>
      <button class="tbtn sbtn" class:on={p.sort === 'size'} title={tr('sort_by_size')} onclick={() => toggleSort(side, 'size')}>Size{p.sort === 'size' ? (p.asc ? '↑' : '↓') : ''}</button>
      <button class="tbtn sbtn" class:on={p.sort === 'date'} title={tr('sort_by_date')} onclick={() => toggleSort(side, 'date')}>Date{p.sort === 'date' ? (p.asc ? '↑' : '↓') : ''}</button>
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
            // Right-clicking inside an existing multi-selection keeps it
            // (bulk ops like Permissions act on the whole selection);
            // right-clicking an unselected entry collapses to it.
            if (!p.sel.includes(e.path)) {
              rowClick(side, e, i, { shiftKey: false, metaKey: false, ctrlKey: false });
            }
            openCtx(side, e, evt.clientX, evt.clientY);
          }}
          ondragstart={(evt) => onDragStart(side, e, i, evt)}
          ondragend={() => (dragSide = null)}
        >
          <span class="ico">{e.isDir ? '🗀' : fileIcon(e.name)}</span>
          <span class="nm" title={e.isSymlink ? `${e.path} (symlink)` : e.path}>{e.name}{e.isSymlink ? ' ↳' : ''}</span>
          <span class="sz">{e.isDir ? '' : fmtSize(e.size)}</span>
          <span class="dt">{fmtTime(e.modifiedMs)}</span>
        </div>
      {/each}
      {#if p.loading}
        <div class="row empty">{tr('loading')}</div>
      {:else if !list.length}
        <div class="row empty">{side === 'remote' && !tab.sessionId ? 'Connect to a server to browse.' : 'Empty folder'}</div>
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
        <button onclick={() => ctxAct((c) => openEntry(c.pane, c.entry))}>{tr('open')}</button>
      {/if}
      <button onclick={() => ctxAct((c) => pasteItems([c.entry], c.pane, c.pane === 'local' ? 'remote' : 'local', 'copy'))} disabled={!active}>
        {ctx.pane === 'remote' ? '⬇ Download' : '⬆ Upload'} to {ctx.pane === 'remote' ? 'Local' : 'Remote'}
      </button>
      <button onclick={() => ctxAct((c) => setClipboard('copy', c.pane))}>{tr('copy_f5')}</button>
      <button onclick={() => ctxAct((c) => setClipboard('move', c.pane))}>{tr('move_f6')}</button>
      <button onclick={() => ctxAct((c) => renameItem(c.pane, c.entry))}>{tr('rename_f2')}</button>
      {#if ctx.pane === 'remote'}
        <button onclick={() => ctxAct((c) => openQuickLook(c.entry, c.pane))}>{tr('quick_look')}</button>
        <button onclick={() => ctxAct((c) => startEdit(c.entry))}>{tr('edit_in_editor')}</button>
        <button onclick={() => ctxAct((c) => openWith(c.entry))}>{tr('open_with_system_app')}</button>
        <button onclick={() => ctxAct((c) => openPerm(c.entry))}>{tr('permissions')}</button>
        {#if ctx.entry.isSymlink}
          <button onclick={() => ctxAct((c) => showLinkTarget(c.entry))}>{tr('show_target')}</button>
        {/if}
      {/if}
      <button class="danger" onclick={() => ctxAct((c) => deleteItems(c.pane, [c.entry]))}>{tr('delete')}</button>
      {#if tab[ctx.pane].sel.length >= 2}
        <button onclick={() => ctxAct((c) => openBulkRename(c.pane))}>Bulk rename… ({tab[ctx.pane].sel.length})</button>
      {/if}
    {/if}
    <button onclick={() => ctxAct((c) => mkdir(c.pane))}>{tr('new_folder_f7')}</button>
    {#if ctx.pane === 'remote' && !ctx.entry}
      <button onclick={() => ctxAct(() => openSymDlg())}>{tr('new_symlink')}</button>
    {/if}
    <button disabled={!clipboard} onclick={() => ctxAct((c) => paste(c.pane))}>{tr('paste_ctrl_v')}</button>
    <button onclick={() => ctxAct((c) => { const p = c.pane === 'local' ? tab.local : tab.remote; p.sel = view(p).map((x) => x.path); })}>{tr('select_all_ctrl_a')}</button>
    <button onclick={() => ctxAct(() => refreshAll())}>{tr('refresh')}</button>
  </div>
{/if}

    {#if ql}
      <div class="qlwrap" onclick={() => (ql = null)}>
        <div class="modal qlmodal" onclick={(e) => e.stopPropagation()}>
          <div class="queue-head">
            Quick look — {ql.path}
            {#if ql.dto && ql.dto.truncated}<span class="count">{tr('truncated')}</span>{/if}
            <span class="spacer"></span>
            <button class="tbtn" onclick={() => (ql = null)}>✕</button>
          </div>
          <div class="qlbody">
            {#if ql.busy}
              <div class="row empty">{tr('loading')}</div>
            {:else if ql.err}
              <div class="row empty">{ql.err}</div>
            {:else if ql.dto.kind === 'text'}
              <pre class="qlpre">{ql.dto.text}</pre>
            {:else if ql.dto.kind === 'image'}
              <img class="qlimg" src={ql.dto.blobUrl} alt={ql.path} />
            {:else if ql.dto.kind === 'pdf'}
              <iframe class="qlpdf" src={ql.dto.blobUrl} title={ql.path}></iframe>
            {:else}
              <div class="row empty">{ql.dto.message || 'No preview available.'}</div>
            {/if}
          </div>
        </div>
      </div>
    {/if}
{#if editing}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) closeEditor(); }}>
    <div class="modal editormodal">
      <div class="queue-head">
        ✎ {editing.path}
        <span class="spacer"></span>
        <span class="count">{editing.text.split('\n').length} lines{editing.dirty ? ' · edited' : ''}</span>
        <button class="tbtn" title={editing.dirty && !editing.armDiscard ? 'Discard unsaved edits?' : 'Close'} onclick={closeEditor} disabled={editing.busy}>✕</button>
      </div>
      {#if editing.error}
        <div class="editerror">⚠ {editing.error}</div>
      {/if}
      <div class="editorbody">
        <pre class="gutter" aria-hidden="true">{Array.from({ length: editing.text.split('\n').length }, (_, i) => i + 1).join('\n')}</pre>
        <textarea
          class="editarea"
          spellcheck="false"
          wrap="off"
          bind:value={editing.text}
          oninput={() => { editing.dirty = true; editing.armDiscard = false; }}
          onscroll={(e) => { const g = e.currentTarget.previousElementSibling; if (g) g.scrollTop = e.currentTarget.scrollTop; }}
          onkeydown={(e) => { if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); saveEdit(); } }}
        ></textarea>
      </div>
      <div class="modal-actions">
        {#if editing.error}
          <button onclick={() => startEdit({ path: editing.path })} disabled={editing.busy}>{tr('re_download_amp_retry')}</button>
          <button onclick={() => (editing = null)} disabled={editing.busy}>{tr('close')}</button>
        {:else}
          <button onclick={discardOrArm} disabled={editing.busy}>
            {editing.dirty && !editing.armDiscard ? 'Discard edits?' : 'Discard'}
          </button>
          <button class="primary" onclick={saveEdit} disabled={editing.busy}>
            {editing.busy ? 'Saving…' : 'Save (Ctrl+S)'}
          </button>
        {/if}
      </div>
    </div>
  </div>
{/if}

{#if settingsOpen && settings}
  <div class="modal-backdrop" onclick={() => (settingsOpen = false)}>
    <div class="modal" onclick={(e) => e.stopPropagation()}>
      <h2>{tr('settings')}</h2>
      <label>{tr('language')}<select bind:value={settings.language} onchange={() => (locale = settings.language || 'en')}>
          {#each LANGUAGES as lang (lang.code)}
            <option value={lang.code}>{lang.endonym}</option>
          {/each}
        </select>
      </label>
      <label>{tr('editor_command_overrides_editor')}<input type="text" bind:value={settings.editor} placeholder="code --wait" />
      </label>
      <label>{tr('speed_limit_kb_s_empty_off')}<input type="number" bind:value={settings.speedLimitKbps} placeholder={tr('unlimited')} />
      </label>
      <label>{tr('default_proxy_pre_fills_new_connections')}<input type="text" bind:value={settings.defaultProxy} placeholder="socks5://127.0.0.1:1080" />
      </label>
      <label>{tr('file_masks_include_exclude_e_g')}<code>{tr('log_git')}</code>)
        <input type="text" bind:value={settings.masks} placeholder={tr('log_git_empty_show_all')} />
      </label>
      <label class="chkline">
        <input type="checkbox" bind:checked={settings.verifyDefault} />{tr('verify_transfers_by_sha_256_by_default')}</label>
      <label class="chkline">
        <input type="checkbox" bind:checked={settings.backupBeforeEdit} />{tr('back_up_files_before_overwriting_edit_sync_as')}<code>.bak-YYYYMMDDHHMMSS</code>
      </label>
<label class="chkline"><input type="checkbox" bind:checked={settings.notifyOnComplete} />{tr('notify_when_a_transfer_completes')}</label>
      <label class="chkline">
        <input type="checkbox" bind:checked={settings.showSyncBtn} />{tr('show_the_synchronize_button')}</label>
      <label class="chkline">
        <input type="checkbox" bind:checked={settings.showStatusBar} />{tr('show_the_status_bar')}</label>
      <label>{tr('accent_color')}<span class="accent-row">
          <input type="color" bind:value={accentPick} onchange={() => applyAccent(accentPick)} />
          {#each ACCENT_PRESETS as c}
            <button class="swatch" style:background={c} title={c} onclick={() => { accentPick = c; applyAccent(c); }}></button>
          {/each}
          <button onclick={() => { accentPick = '#0a84ff'; applyAccent(null); }}>{tr('default')}</button>
        </span>
      </label>
      <div class="km-box">
        <h3>{tr('keyboard_shortcuts')}<span class="km-hint">{tr('record_then_press_the_new_keys_esc_cancels')}</span></h3>
        {#each KEY_ACTIONS as a}
          <div class="km-row">
            <span class="km-label">{tr('km_' + a.id)}</span>
            <code class="km-accel">{recordingAction === a.id ? 'press keys…' : effectiveAccel(a.id)}</code>
            {#if recordingAction === a.id}
              <button class="km-rec on" onclick={() => (recordingAction = null)}>{tr('cancel')}</button>
            {:else}
              <button class="km-rec" onclick={() => startRecording(a.id)}>{tr('record')}</button>
            {/if}
            {#if settings.keymap && settings.keymap[a.id]}
              <button onclick={() => resetKey(a.id)}>{tr('reset')}</button>
            {/if}
          </div>
        {/each}
      </div>
      {#if settingsErr}<p class="modal-p">{settingsErr}</p>{/if}
      <div class="modal-p">
        <button onclick={checkUpdates}>{tr('check_for_updates')}</button>
        {updateStatus ? ` — ${updateStatus}` : ''}
      </div>
      <div class="modal-actions">
        <button onclick={() => (settingsOpen = false)}>{tr('cancel')}</button>
        <button class="primary" onclick={saveSettings}>{tr('save_2')}</button>
      </div>
    </div>
  </div>
{/if}

{#if hostKeyPrompt}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>{tr('unknown_host_key')}</h2>
      <p class="modal-p">{tr('the_server')}<b>{hostKeyPrompt.host}</b>{tr('is_not_in_your_trusted_keys_this_is_the_first_time_skiff_has_connected_to_it_verify_the_fingerprint_matches_what_the_server_operator_expects_then_trust_it')}</p>
      <code class="fp">SHA256:{hostKeyPrompt.fp.split(':').pop() || hostKeyPrompt.fp}</code>
      <div class="modal-actions">
        <button onclick={() => (hostKeyPrompt = null)}>{tr('cancel')}</button>
        <button class="primary" onclick={trustAndRetry}>{tr('trust_and_connect')}</button>
      </div>
    </div>
  </div>
{/if}

{#if syncOpen}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) syncOpen = false; }}>
    <div class="modal syncmodal">
      <div class="queue-head">
        Synchronize — {tab.local.path || '.'} ⇄ {tab.remote.path || '.'}
        <span class="spacer"></span>
        <button class="tbtn" onclick={() => (syncOpen = false)}>✕</button>
      </div>
      <div class="syncmodes">
        <label><input type="radio" bind:group={syncMode} value="mirrorLeftToRight" onchange={runSyncPlan} />{tr('mirror_left_right')}</label>
        <label><input type="radio" bind:group={syncMode} value="mirrorRightToLeft" onchange={runSyncPlan} />{tr('mirror_right_left')}</label>
        <label><input type="radio" bind:group={syncMode} value="twoWayUpdate" onchange={runSyncPlan} />{tr('two_way_update_never_deletes')}</label>
      </div>
      {#if syncPlan}
        <div class="syncsum">
          {syncPlan.copies.length} cop{syncPlan.copies.length === 1 ? 'y' : 'ies'} · {syncPlan.deletes.length} delete{syncPlan.deletes.length === 1 ? '' : 's'}
          {#if syncPlan.deletes.length}<span class="syncwarn">{tr('deletes_are_permanent')}</span>{/if}
        </div>
        <div class="synclist">
          {#each syncPlan.copies.slice(0, 60) as c (c.rel + c.from)}
            <div class="syncrow">{c.from === 'left' ? '→' : '←'} {c.rel}{c.isDir ? '/' : ''} <span class="count">{fmtSize(c.size)}</span></div>
          {/each}
          {#each syncPlan.deletes.slice(0, 60) as d (d.side + d.rel)}
            <div class="syncrow del">✕ {d.side === 'left' ? 'local' : 'remote'}: {d.rel}{d.isDir ? '/' : ''}</div>
          {/each}
          {#if syncPlan.copies.length + syncPlan.deletes.length > 120}
            <div class="count">{tr('list_truncated')}</div>
          {/if}
          {#if !syncPlan.copies.length && !syncPlan.deletes.length}
            <div class="count">{tr('folders_already_match_nothing_to_do')}</div>
          {/if}
        </div>
      {:else}
        <div class="count">{tr('planning')}</div>
      {/if}
      <div class="modal-actions">
        <button onclick={() => (syncOpen = false)}>{tr('cancel')}</button>
        <button
          class="primary"
          disabled={!syncPlan || syncBusy || syncPlan.copies.length + syncPlan.deletes.length === 0}
          onclick={execSync}
        >
          {syncBusy ? 'Working…' : 'Apply plan'}
        </button>
      </div>
    </div>
  </div>
{/if}

{#if conflict}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>{tr('files_already_exist')}</h2>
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
        <button onclick={() => { const r = conflict.resolve; conflict = null; r('cancel'); }}>{tr('cancel_transfer')}</button>
        <button onclick={() => { const r = conflict.resolve; conflict = null; r('skip'); }}>{tr('skip_these')}</button>
        <button class="primary" onclick={() => { const r = conflict.resolve; conflict = null; r('overwrite'); }}>{tr('overwrite_all')}</button>
      </div>
    </div>
  </div>
{/if}

{#if cmpApply}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>{tr('make_left_like_right_2')}</h2>
      <p class="modal-p">{tr('copy')}<b>{cmpApply.copy}</b> item(s) from {tab.label} to the local pane
        (folders expand recursively, existing files are overwritten) and
        delete <b>{cmpApply.del}</b>{tr('left_only_item_s_this_cannot_be_undone')}</p>
      <div class="modal-actions">
        <button onclick={() => { const r = cmpApply.resolve; cmpApply = null; r(false); }}>{tr('cancel')}</button>
        <button class="primary" onclick={() => { const r = cmpApply.resolve; cmpApply = null; r(true); }}>{tr('apply')}</button>
      </div>
    </div>
  </div>
{/if}

{#if perm}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>Permissions{perm.items.length > 1 ? ` (${perm.items.length} items)` : ''}</h2>
      <p class="modal-p">
        {perm.items.length === 1 ? perm.items[0].name : `${perm.items.length} selected items`}
        — current: <code>{modeToSym(perm.items[0]?.mode, perm.items[0]?.isDir)}</code>
        {perm.items[0]?.mode ? `0o${perm.items[0].mode.toString(8).padStart(3, '0')}` : ''}
      </p>
      <div class="permgrid">
        {#each [['Owner', 6], ['Group', 3], ['Other', 0]] as [label, shift] (label)}
          <div class="permrow">
            <span class="permlabel">{label}</span>
            {#each [['r', 2], ['w', 1], ['x', 0]] as [c, b] (c)}
              <label class="permbox">
                <input type="checkbox" checked={(perm.bits >> (shift + b)) & 1} onchange={(e) => togglePermBit(shift + b, e.target.checked)} />
                {c}
              </label>
            {/each}
          </div>
        {/each}
      </div>
      <div class="permoct">0o{perm.bits.toString(8).padStart(3, '0')} · {modeToSym(perm.bits, perm.items[0]?.isDir)}</div>
      {#if active?.protocol === 'sftp'}
        <div class="permown">
          <label>{tr('uid')}<input type="number" min="0" bind:value={perm.uid} placeholder="—" /></label>
          <label>{tr('gid')}<input type="number" min="0" bind:value={perm.gid} placeholder="—" /></label>
          <span class="permhint">{tr('blank_unchanged')}</span>
        </div>
      {/if}
      <div class="modal-actions">
        <button onclick={() => (perm = null)}>{tr('cancel')}</button>
        <button class="primary" disabled={perm.busy} onclick={applyPerm}>{perm.busy ? 'Applying…' : 'Apply'}</button>
      </div>
    </div>
  </div>
{/if}

{#if symLnk}
  <div class="modal-backdrop">
    <div class="modal">
      <h2>{tr('new_symlink_2')}</h2>
      <p class="modal-p">{tr('created_in')}<b>{tab.remote.path || '.'}</b>:</p>
      <div class="symlnk-form">
        <label>{tr('link_name')}<input type="text" bind:value={symLnk.name} placeholder="latest" /></label>
        <label>{tr('target')}<input type="text" bind:value={symLnk.target} placeholder="backup/nas-2026-12-05.tar.gz" /></label>
      </div>
      <div class="modal-actions">
        <button onclick={() => (symLnk = null)}>{tr('cancel')}</button>
        <button class="primary" disabled={symLnk.busy || !symLnk.name.trim() || !symLnk.target.trim()} onclick={createSymlink}>{tr('create')}</button>
      </div>
    </div>
  </div>
{/if}

{#if linkInfo}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) linkInfo = null; }}>
    <div class="modal">
      <h2>{tr('symlink_target')}</h2>
      <p class="modal-p"><b>{linkInfo.name}</b>{tr('points_to')}</p>
      <code class="fp">{linkInfo.target}</code>
      <div class="modal-actions">
        <button class="primary" onclick={() => (linkInfo = null)}>{tr('close')}</button>
      </div>
    </div>
  </div>
{/if}

{#if bulkRen}
  <div class="modal-backdrop">
    <div class="modal bulk">
      <h2>Bulk rename — {bulkRen.side === 'local' ? 'Local' : tab.label} ({tab[bulkRen.side].sel.length} selected)</h2>
      <div class="brmodes">
        <button class:on={bulkRen.mode === 'regex'} onclick={() => (bulkRen.mode = 'regex')}>{tr('find_amp_replace')}</button>
        <button class:on={bulkRen.mode === 'number'} onclick={() => (bulkRen.mode = 'number')}>{tr('numbering')}</button>
      </div>
      {#if bulkRen.mode === 'regex'}
        <div class="brform">
          <label>{tr('regex')}<input type="text" bind:value={bulkRen.pattern} placeholder="\.bin$" /></label>
          <label>{tr('replace_with')}<input type="text" bind:value={bulkRen.replace} placeholder=".bak" /></label>
          <label class="brcheck"><input type="checkbox" bind:checked={bulkRen.ci} />{tr('case_insensitive')}</label>
        </div>
      {:else}
        <div class="brform">
          <label>{tr('prefix')}<input type="text" bind:value={bulkRen.prefix} placeholder="IMG_" /></label>
          <div class="brrow3">
            <label>{tr('start')}<input type="number" bind:value={bulkRen.start} /></label>
            <label>{tr('pad')}<input type="number" min="1" max="9" bind:value={bulkRen.pad} /></label>
            <label>{tr('suffix')}<input type="text" bind:value={bulkRen.suffix} placeholder="_v2" /></label>
          </div>
          <span class="permhint">{tr('extensions_are_kept_numbers_follow_the_current_sort_order')}</span>
        </div>
      {/if}
      <div class="brpreview">
        {#each bulkRows as r (r.entry.path)}
          <div class="brrow" class:bad={!!r.problem && r.problem !== 'unchanged'}>
            <span class="brold">{r.old}</span>
            <span class="brarrow">→</span>
            <span class="brnew">{r.next}</span>
            {#if r.problem}<span class="brerr">{r.problem}</span>{/if}
          </div>
        {/each}
      </div>
      <div class="modal-actions">
        <button onclick={() => (bulkRen = null)}>{tr('cancel')}</button>
        <button class="primary" disabled={bulkRen.busy} onclick={applyBulkRename}>
          Apply ({bulkRows.filter((r) => !r.problem && r.next !== r.old).length})
        </button>
      </div>
    </div>
  </div>
{/if}

{#if connectOpen}
  <div class="modal-backdrop" onclick={(e) => { if (e.target === e.currentTarget) connectOpen = false; }}>
    <div class="modal">
      <h2>{tr('new_connection_2')}</h2>
      <label>{tr('protocol')}<select bind:value={form.protocol}>
          <option value="sftp">{tr('sftp_ssh')}</option>
          <option value="ftp">{tr('ftp')}</option>
          <option value="webdav">{tr('webdav')}</option>
          <option value="smb">{tr('smb2_3_windows_samba')}</option>
          <option value="s3">{tr('s3_object_storage')}</option>
        </select>
      </label>
      <label>{tr('label_optional')}<input type="text" bind:value={form.label} placeholder="my-nas" />
      </label>
<label>{tr('group_optional')}<input type="text" bind:value={form.group} placeholder={tr('e_g_home_work_groups_the_sidebar')} />
</label>
{#if form.protocol === 'sftp'}
<label class="chkline"><input type="checkbox" bind:checked={form.useAgent} />{tr('use_ssh_agent_windows_pageant')}</label>
{/if}
{#if form.protocol === 'ftp'}
<label>{tr('ftp_character_set')}<select bind:value={form.ftpEncoding}>
    <option value="">{tr('utf_8_default')}</option>
    <option value="latin-1">{tr('latin_1_iso_8859_1')}</option>
    <option value="windows-1252">{tr('windows_1252')}</option>
    <option value="windows-1250">{tr('windows_1250')}</option>
    <option value="shift_jis">{tr('shift_jis')}</option>
    <option value="gbk">{tr('gbk')}</option>
  </select>
</label>
{/if}
{#if form.protocol === 's3'}
<label>{tr('bucket')}<input type="text" bind:value={form.bucket} placeholder="my-bucket" />
</label>
<label>{tr('region_optional')}<input type="text" bind:value={form.region} placeholder="us-east-1" />
</label>
<label class="chkline"><input type="checkbox" bind:checked={form.pathStyle} />{tr('path_style_addressing_minio_ceph_rgw')}</label>
<div class="km-hint">{tr('s3_endpoint_hint')}</div>
{/if}
      <label>{tr('host')}<input type="text" bind:value={form.host} placeholder="192.168.1.10" />
      </label>
      <label>Port (optional — {form.protocol === 'sftp' ? '22' : form.protocol === 'ftp' ? '21' : form.protocol === 'webdav' ? '80' : form.protocol === 's3' ? '443' : '445'} by default)
        <input type="text" bind:value={form.port} />
      </label>
      <label>{tr('user')}<input type="text" bind:value={form.user} placeholder={tr('anonymous')} />
        <label>{tr('proxy_sftp_webdav_only')}</label>
        <input type="text" bind:value={form.proxy} placeholder="socks5://127.0.0.1:1080" />
      </label>
      <label>{tr('password_ftp_anonymous_leave_empty')}</label>
      <input type="password" bind:value={form.password} />
      <label>{tr('ssh_key_path_sftp_optional')}<input type="text" bind:value={form.keyPath} placeholder="~/.ssh/id_ed25519" />
      </label>
      {#if form.protocol === 'ftp' || form.protocol === 'ftps'}
        <label class="actrow"><input type="checkbox" bind:checked={form.active} />{tr('active_mode_the_server_connects_back_to_us_for_data_transfers')}</label>
      {/if}
      <label>{tr('start_directory_remote_optional')}<input type="text" bind:value={form.startDir} placeholder="/var/www" />
      </label>
<label>{tr('file_masks_this_session')}<input type="text" bind:value={form.mask} placeholder={tr('log_git_empty_global')} />
</label>
      <label>{tr('local_folder_optional')}<input type="text" bind:value={form.localDir} placeholder="~/Downloads" />
      </label>
      <label class="remember">
        <input type="checkbox" bind:checked={form.remember} />{tr('remember_this_connection_password_goes_to_the_os_keychain')}</label>
      {#if connectErr}
        <div class="modal-err">{connectErr}</div>
      {/if}
      <div class="modal-actions">
        <button onclick={() => (connectOpen = false)}>{tr('cancel')}</button>
        <button class="primary" onclick={connect} disabled={!form.host.trim() || !form.user.trim()}>{tr('connect')}</button>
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
  .spark { width: 160px; height: 32px; margin-left: 10px; vertical-align: middle; }
  .accent-row { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; margin-top: 4px; }
  .accent-row input[type="color"] { width: 34px; height: 24px; padding: 0; border: 1px solid var(--border, #444); border-radius: 4px; background: none; }
  .swatch { width: 20px; height: 20px; border-radius: 50%; border: 1px solid rgba(255, 255, 255, 0.25); cursor: pointer; }
  .km-box { margin-top: 10px; border-top: 1px solid var(--border, #333); padding-top: 8px; }
  .km-box h3 { margin: 0 0 6px; font-size: 13px; }
  .km-hint { color: var(--muted-foreground, #888); font-weight: normal; font-size: 11px; }
  .km-row { display: flex; align-items: center; gap: 8px; padding: 3px 0; font-size: 12px; }
  .km-label { flex: 1; }
  .km-accel { background: var(--row-hover, rgba(255, 255, 255, 0.06)); padding: 2px 8px; border-radius: 4px; font-size: 11px; }
  .km-rec.on { color: #ff9f0a; }
  .side-group { color: var(--muted-foreground, #888); font-size: 11px; text-transform: uppercase; letter-spacing: 0.4px; padding: 8px 14px 2px; }
  .side-item.dragover { outline: 1px dashed var(--accent, #0a84ff); outline-offset: -1px; }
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
  .tbtn.sbtn.on { color: var(--accent, #0a84ff); }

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
  .rows.dropok { background: color-mix(in srgb, var(--accent, #0a84ff) 7%, transparent); outline: 1px dashed var(--accent, #0a84ff); outline-offset: -2px; }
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
  .actrow { display: flex; align-items: center; gap: 8px; font-size: 13px; }
  .actrow input[type="checkbox"] { width: auto; margin: 0; flex: none; }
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
  .modal-actions button.primary { background: var(--accent, #0a84ff); border-color: var(--accent, #0a84ff); color: #fff; }
  .modal-actions button.primary:disabled { opacity: 0.4; cursor: default; }

  .tabbar {
    display: flex; align-items: center; gap: 4px; padding: 6px 8px 0;
    border-bottom: 1px solid var(--border, #333); overflow-x: auto; flex: none;
  }
  .tab {
    display: flex; align-items: center; gap: 6px; padding: 6px 10px;
    font-size: 12px; border: 1px solid var(--border, #444); border-bottom: none;
    border-radius: 8px 8px 0 0; cursor: pointer; color: var(--muted-foreground, #999);
    background: transparent; white-space: nowrap; max-width: 200px; flex: none;
  }
  .tab.on { color: inherit; background: var(--accent, #2a2a2e); }
  .tab .tlabel { overflow: hidden; text-overflow: ellipsis; }
  .tclose {
    border: none; background: none; color: var(--muted-foreground, #888); cursor: pointer;
    font-size: 10px; padding: 1px 4px; border-radius: 4px; font-family: inherit; flex: none;
  }
  .tclose:hover { color: #ff5f57; background: var(--row-hover, rgba(255, 255, 255, 0.1)); }
  .tnew {
    border: 1px dashed var(--border, #444); background: none; color: var(--muted-foreground, #999);
    cursor: pointer; font-size: 13px; padding: 4px 10px; border-radius: 8px; font-family: inherit; flex: none;
  }
  .tnew:hover { color: inherit; background: var(--accent, #2a2a2e); }

  .findinput {
    flex: 1; min-width: 140px; padding: 4px 8px; font: inherit; font-size: 12px;
    background: var(--background, #141416); color: inherit;
    border: 1px solid var(--border, #444); border-radius: 6px;
  }
  .findstatus { padding: 4px 10px; font-size: 11px; color: var(--muted-foreground, #888); }
  .findrows { max-height: 220px; overflow-y: auto; }
  .findrows .fpath { flex: 1.4; }

  .cmppaths {
    flex: 1; min-width: 120px; overflow: hidden; text-overflow: ellipsis;
    white-space: nowrap; font-size: 11px; color: var(--muted-foreground, #888);
  }
  .cmpstat { flex: none; width: 86px; font-size: 11px; text-align: center; border-radius: 5px; padding: 1px 0; }
  .cmpstat.s-same { color: var(--muted-foreground, #888); }
  .cmpstat.s-differs { color: #ffd60a; background: rgba(255, 214, 10, 0.12); }
  .cmpstat.s-left { color: #ff9f0a; background: rgba(255, 159, 10, 0.12); }
  .cmpstat.s-right { color: var(--accent, #0a84ff); background: color-mix(in srgb, var(--accent, #0a84ff) 15%, transparent); }

  .permgrid { display: flex; flex-direction: column; gap: 6px; margin: 10px 0; }
  .permrow { display: flex; align-items: center; gap: 12px; }
  .permlabel { width: 52px; font-size: 12px; color: var(--muted-foreground, #888); }
  .permbox { display: flex; align-items: center; gap: 4px; font-size: 13px; }
  .permoct { font-family: monospace; font-size: 13px; margin-bottom: 8px; }
  .permown { display: flex; align-items: center; gap: 10px; margin: 8px 0; font-size: 12px; }
  .permown input { width: 84px; }
  .permhint { color: var(--muted-foreground, #888); font-size: 11px; }

  .symlnk-form { display: flex; flex-direction: column; gap: 8px; margin: 10px 0; }
  .symlnk-form label { display: flex; flex-direction: column; gap: 4px; font-size: 12px; }

  .modal.bulk { width: 580px; max-width: 92vw; }
  .brmodes { display: flex; gap: 6px; margin: 8px 0; }
  .brmodes button {
    padding: 4px 12px; border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 6px; background: transparent; color: inherit;
    font-size: 12px; cursor: pointer;
  }
  .brmodes button.on { border-color: var(--accent, #0a84ff); color: var(--accent, #0a84ff); }
  .brform { display: flex; flex-direction: column; gap: 6px; margin: 8px 0; }
  .brform label { display: flex; flex-direction: column; gap: 3px; font-size: 12px; }
  .brrow3 { display: flex; gap: 8px; }
  .brrow3 label { flex: 1; }
  .brcheck { flex-direction: row; align-items: center; gap: 6px; }
  .brpreview {
    max-height: 260px; overflow-y: auto; margin: 8px 0;
    border: 1px solid rgba(255, 255, 255, 0.1); border-radius: 8px;
  }
  .brrow {
    display: flex; gap: 8px; align-items: baseline; padding: 4px 10px;
    font-size: 12px; border-bottom: 1px solid rgba(255, 255, 255, 0.04);
  }
  .brold {
    flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    color: var(--muted-foreground, #999);
  }
  .brarrow { color: var(--muted-foreground, #666); flex: none; }
  .brnew { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .brerr { color: #ff453a; font-size: 11px; flex: none; }
  .brrow.bad .brnew { color: #ff453a; }
  .brrow:not(.bad) .brerr { color: var(--muted-foreground, #888); }
.limin {
  width: 70px;
}
.qlwrap {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  z-index: 60;
  display: flex;
  align-items: center;
  justify-content: center;
}
.qlmodal {
  width: min(920px, 92vw);
  max-height: 86vh;
  display: flex;
  flex-direction: column;
}
.qlbody {
  overflow: auto;
  padding: 8px 12px 12px;
}
.qlpre {
  margin: 0;
  white-space: pre-wrap;
  word-break: break-all;
  font-family: var(--mono, monospace);
  font-size: 12px;
  line-height: 1.5;
}
.qlimg {
  max-width: 100%;
  max-height: 70vh;
  display: block;
  margin: 0 auto;
}
.qlpdf {
  width: 100%;
  height: 70vh;
  border: 0;
}
  /* --- sync modal (M5.1) --- */
  .syncmodal { max-width: 560px; }
  .syncmodes { display: flex; flex-direction: column; gap: 6px; padding: 10px 14px; border-bottom: 1px solid var(--border); font-size: 13px; }
  .syncmodes label { display: flex; gap: 8px; align-items: center; cursor: pointer; }
  .syncsum { padding: 8px 14px; font-size: 12.5px; color: var(--muted, #999); display: flex; gap: 10px; align-items: center; }
  .syncwarn { color: var(--danger, #e5484d); }
  .synclist { max-height: 340px; overflow-y: auto; padding: 4px 14px 10px; font-size: 12.5px; }
  .syncrow { padding: 2px 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .syncrow.del { color: var(--danger, #e5484d); }
  /* --- M5.2 built-in editor --- */
  .editormodal { width: min(880px, 94vw); height: min(660px, 86vh); display: flex; flex-direction: column; padding: 0; }
  .editorbody { flex: 1; display: flex; min-height: 0; border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); }
  .gutter { margin: 0; padding: 8px 8px 8px 4px; min-width: 3.5em; text-align: right; overflow: hidden; user-select: none; color: var(--muted, #888); background: rgb(255 255 255 / 0.03); font-family: ui-monospace, Menlo, Consolas, monospace; font-size: 12.5px; line-height: 1.5; white-space: pre; }
  .editarea { flex: 1; margin: 0; padding: 8px; border: 0; outline: none; resize: none; background: transparent; color: inherit; font-family: ui-monospace, Menlo, Consolas, monospace; font-size: 12.5px; line-height: 1.5; white-space: pre; overflow: auto; }
  .editerror { padding: 8px 14px; font-size: 12.5px; color: var(--danger, #e5484d); border-bottom: 1px solid var(--border); }
  .findmode { background: var(--bg, #1b1b1f); color: inherit; border: 1px solid var(--border); border-radius: 6px; font-size: 12px; padding: 3px 4px; }
</style>
