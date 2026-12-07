// Mock Tauri bridge for browser-only rendering (?mock=1).
//
// Uses the official @tauri-apps/api/mocks mockIPC so invoke + the event
// system behave exactly like the real bridge. Canned data makes the real UI
// render in a plain browser — used exclusively for README / GitHub-page
// screenshots. Never active in the shipped app (the query parameter must be
// present explicitly).

import { mockIPC } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';

const NOW = Date.now();
const DAY = 86400000;

// M7.3: settings are stateful in mock mode so Save -> reopen round-trips.
let mockSettings = { editor: null, speedLimitKbps: null, verifyDefault: false, defaultProxy: null, backupBeforeEdit: true, masks: null, notifyOnComplete: true, accent: null, keymap: {}, showSyncBtn: true, showStatusBar: true, language: 'en' };
function e(name, path, isDir, size, ageDays) {
  return {
    name,
    path,
    isDir,
    size,
    modifiedMs: NOW - Math.round(ageDays * DAY),
    mode: 0,
    isSymlink: false,
  };
}

const HOME = '/home/demo';

const LOCAL_DIRS = {
  [HOME]: [
    e('Documents', `${HOME}/Documents`, true, 0, 2),
    e('Downloads', `${HOME}/Downloads`, true, 0, 1),
    e('Pictures', `${HOME}/Pictures`, true, 0, 5),
    e('Projects', `${HOME}/Projects`, true, 0, 0.2),
    e('readme.md', `${HOME}/readme.md`, false, 4321, 6),
    e('notes.txt', `${HOME}/notes.txt`, false, 1123, 12),
    e('backup.zip', `${HOME}/backup.zip`, false, 152 * 1024 * 1024, 20),
  ],
  [`${HOME}/Documents`]: [
    e('invoice-2026.pdf', `${HOME}/Documents/invoice-2026.pdf`, false, 88 * 1024, 3),
    e('tax-2025.pdf', `${HOME}/Documents/tax-2025.pdf`, false, 142 * 1024, 40),
    e('resume.md', `${HOME}/Documents/resume.md`, false, 6210, 9),
  ],
  [`${HOME}/Downloads`]: [
    e('ubuntu-24.04.iso', `${HOME}/Downloads/ubuntu-24.04.iso`, false, Math.round(5.7 * 1024 * 1024 * 1024), 1),
    e('skiff-0.1.0.dmg', `${HOME}/Downloads/skiff-0.1.0.dmg`, false, Math.round(9.4 * 1024 * 1024), 0.1),
  ],
  [`${HOME}/Projects`]: [
    e('skiff', `${HOME}/Projects/skiff`, true, 0, 0.05),
    e('dotfiles', `${HOME}/Projects/dotfiles`, true, 0, 30),
  ],
};

const REMOTE = {
  '.': [
    e('www', 'www', true, 0, 1),
    e('backup', 'backup', true, 0, 0.3),
    e('shared', 'shared', true, 0, 4),
    e('music', 'music', true, 0, 15),
    e('docker-compose.yml', 'docker-compose.yml', false, 2153, 2),
    e('install.sh', 'install.sh', false, 8412, 8),
    e('.env', '.env', false, 312, 8),
    { ...e('latest', 'latest', false, 8, 0.1), isSymlink: true },
  ],
  'www': [
    e('assets', 'www/assets', true, 0, 1),
    e('index.html', 'www/index.html', false, 14 * 1024, 1),
    e('style.css', 'www/style.css', false, 61 * 1024, 1),
  ],
  backup: [
    e('nas-2026-11-30.tar.gz', 'backup/nas-2026-11-30.tar.gz', false, Math.round(2.3 * 1024 * 1024 * 1024), 6),
    e('nas-2026-12-05.tar.gz', 'backup/nas-2026-12-05.tar.gz', false, Math.round(2.4 * 1024 * 1024 * 1024), 0.4),
  ],
};

const SESSION = {
  id: 'my-nas',
  protocol: 'sftp',
  host: '192.168.1.50',
  port: 22,
  user: 'demo',
  keyPath: null,
  startDir: null,
  localDir: null,
  group: 'Home',
};

const SESSION2 = {
  id: 'web-host',
  protocol: 'ftp',
  host: '192.168.1.70',
  port: 21,
  user: 'demo',
  keyPath: null,
  startDir: null,
  localDir: null,
  group: 'Home',
};

/// Simulated transfer: ramps progress events over ~7s, then resolves.
function fakeTransfer(args, total, dir) {
  const started = Date.now();
  const durationMs = 7000;
  return new Promise((resolve) => {
    const timer = setInterval(() => {
      const frac = Math.min(1, (Date.now() - started) / durationMs);
      const bytes = Math.min(total, Math.round(total * frac * (0.92 + Math.random() * 0.08)));
      emit('transfer-progress', {
        name: dir === 'down' ? args.remote : args.local,
        dir,
        bytes,
        total,
      }).catch(() => {});
      if (frac >= 1) {
        clearInterval(timer);
        resolve(total);
      }
    }, 300);
  });
}

export function installMock() {
  mockIPC(
    (cmd, args) => {
      switch (cmd) {
        case 'make_sync_plan': {
        // JS port of core/src/sync.rs plan() — browser-mode fidelity for
        // mock UI verification. Keep in sync with the Rust engine.
        const TOL = 2000;
        const l = new Map(args.left.map((e) => [e.rel, e]));
        const r = new Map(args.right.map((e) => [e.rel, e]));
        const keys = [...new Set([...l.keys(), ...r.keys()])].sort();
        const copies = [];
        const deletes = [];
        const mode = args.mode || 'twoWayUpdate';
        for (const k of keys) {
          const a = l.get(k);
          const b = r.get(k);
          if (a && b) {
            if (a.isDir || b.isDir) continue;
            if (a.size === b.size && Math.abs(a.modifiedMs - b.modifiedMs) <= TOL) continue;
            if (mode === 'mirrorLeftToRight') {
              copies.push({ rel: k, from: 'left', to: 'right', size: a.size, isDir: false });
            } else if (mode === 'mirrorRightToLeft') {
              copies.push({ rel: k, from: 'right', to: 'left', size: b.size, isDir: false });
            } else {
              if (a.modifiedMs === b.modifiedMs) continue;
              if (a.modifiedMs > b.modifiedMs) {
                copies.push({ rel: k, from: 'left', to: 'right', size: a.size, isDir: false });
              } else {
                copies.push({ rel: k, from: 'right', to: 'left', size: b.size, isDir: false });
              }
            }
          } else if (a) {
            if (mode === 'mirrorRightToLeft') deletes.push({ rel: k, side: 'left', isDir: a.isDir });
            else copies.push({ rel: k, from: 'left', to: 'right', size: a.size, isDir: a.isDir });
          } else if (b) {
            if (mode === 'mirrorLeftToRight') deletes.push({ rel: k, side: 'right', isDir: b.isDir });
            else copies.push({ rel: k, from: 'right', to: 'left', size: b.size, isDir: b.isDir });
          }
        }
        // subsume file deletes under deleted dirs (deepest-first contract)
        const dirDels = deletes.filter((d) => d.isDir).map((d) => d.rel + '/');
        const kept = deletes.filter((d) => d.isDir || !dirDels.some((pre) => d.rel.startsWith(pre)));
        return { copies, deletes: kept };
      }
      case 'home_dir':
          return HOME;
        case 'list_sessions':
          return [SESSION, SESSION2];
        case 'list_local':
          return new Promise((r) => setTimeout(() => r((LOCAL_DIRS[args.path] || []).map((e) => ({ ...e, mode: e.isDir ? 0o755 : 0o644 }))), 80));
        case 'list_remote': {
          const key = (args.path || '.').replace(/^\/+|\/+$/g, '') || '.';
          return new Promise((r) => setTimeout(() => r((REMOTE[key] || []).map((e) => ({ ...e, mode: e.isDir ? 0o755 : 0o644 }))), 80));
        }
        case 'remote_readlink':
          return 'backup/nas-2026-12-05.tar.gz';
        case 'walk_local': {
          // Flatten the canned tree so directory copies expand in mock mode.
          const out = [];
          const cap = args.maxItems || 5000;
          const stack = [args.root || HOME];
          while (stack.length && out.length < cap) {
            const dir = stack.pop();
            for (const e of LOCAL_DIRS[dir] || []) {
              out.push({ ...e });
              if (e.isDir) stack.push(e.path);
            }
          }
          return out;
        }
        case 'walk_remote': {
          const out = [];
          const cap = args.maxItems || 5000;
          const stack = [args.root || '.'];
          while (stack.length && out.length < cap) {
            const dir = stack.pop();
            for (const e of REMOTE[dir] || []) {
              out.push({ ...e });
              if (e.isDir) stack.push(e.path);
            }
          }
          return out;
        }
      case 'plugin:updater|check_update':
        return { version: '0.2.0', note: 'mock update' };
      case 'get_settings':
        return mockSettings;
      case 'set_settings':
        mockSettings = { ...mockSettings, ...(args.settings || {}) };
        return {};
      case 'take_pending_uri':
        return null;
      case 'open_with_remote':
        return '/tmp/skiff-open-mock.txt';
      case 'backup_name_cmd':
        return `${args.name}.bak-20261207120000`;
      case 'read_edit_text':
        return '# mock config\nname = skiff-demo\nport = 8080\n\n# edited in the built-in editor\nverbose = true\n';
      case 'edit_remote':
        return '/tmp/skiff-edit-mock.txt';
      case 'finish_edit':
        return args.upload === false ? 'discarded' : 'uploaded';
      case 'quick_look':
        return { kind: 'text', text: 'mock preview\nline two\n', data: null, mime: null, size: 42, truncated: false, message: null };
      case 'quick_look_local':
        return { kind: 'text', text: 'local mock preview\n', data: null, mime: null, size: 21, truncated: false, message: null };
        case 'remote_find': {
          // Canned recursive results across the demo tree, glob-filtered
          // like the backend (* and ?, case-insensitive).
          const items = [
            { path: 'backup/nas-2026-12-05.tar.gz', name: 'nas-2026-12-05.tar.gz', isDir: false, size: Math.round(2.4 * 1024 * 1024 * 1024), modifiedMs: NOW - Math.round(0.4 * DAY) },
            { path: 'backup/nas-2026-11-30.tar.gz', name: 'nas-2026-11-30.tar.gz', isDir: false, size: Math.round(2.3 * 1024 * 1024 * 1024), modifiedMs: NOW - Math.round(6 * DAY) },
            { path: 'www/index.html', name: 'index.html', isDir: false, size: 14 * 1024, modifiedMs: NOW - Math.round(1 * DAY) },
          ];
          const pat = (args.pattern || '').trim();
          const mode = args.mode || 'glob';
          let filtered = items;
          if (pat) {
            if (mode === 'regex') {
              // Mirrors the backend: regex tested against name AND path.
              const rx = new RegExp(pat, 'i');
              filtered = items.filter((x) => rx.test(x.name) || rx.test(x.path));
            } else {
              const rx = new RegExp(
                '^' + pat.replace(/[.+^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*').replace(/\?/g, '.') + '$',
                'i'
              );
              filtered = items.filter((x) => rx.test(x.name));
            }
          }
          emit('find-progress', { findId: args.findId, scanned: 4, matched: filtered.length }).catch(() => {});
          return new Promise((r) => setTimeout(() => r([filtered, false, 12]), 600));
        }
        case 'local_exists':
          return false;
        case 'stat_remote':
          return null;
        case 'temp_dir':
          return '/tmp/skiff-mock';
        case 'save_log':
          return `${HOME}/.config/skiff/transfer-log.txt`;
        case 'download':
          return fakeTransfer(args, 48 * 1024 * 1024, 'down');
        case 'upload':
          return fakeTransfer(args, 12 * 1024 * 1024, 'up');
        case 'load_queue': {
          // ?restore=1 simulates "unfinished transfers from last session"
          if (!new URLSearchParams(window.location.search).has('restore')) return '';
          return JSON.stringify([
            { id: 'rq-1', kind: 'down', sessionId: 'my-nas', src: '/backup/ubuntu-24.04.iso', dst: '/home/demo/Downloads/ubuntu-24.04.iso', name: 'ubuntu-24.04.iso', total: 966367641, resume: true },
            { id: 'rq-2', kind: 'up', sessionId: 'my-nas', src: '/home/demo/notes.txt', dst: '/www/notes.txt', name: 'notes.txt', total: 128, resume: false },
          ]);
        }
        default:
          // Mutations (connect, mkdir, rename, remove, cancel, …): succeed.
          return new Promise((r) => setTimeout(() => r({}), 50));
      }
    },
    { shouldMockEvents: true }
  );
}

// M7.1: simulate protocol activation in browser mode —
//   ?mock=1&uri=skiff%3A%2F%2Fconnect%3Fproto%3Dftp%26host%3Ddemo
// emits the same kind-tagged payload the Tauri backend sends on a
// skiff:// activation (warm start). The shots driver uses this to verify
// the deep-link flow end to end.
{
  const uri = new URLSearchParams(location.search).get('uri');
  if (uri && uri.startsWith('skiff://')) {
    const rest = uri.slice('skiff://'.length);
    const q = rest.indexOf('?');
    const action = q === -1 ? rest : rest.slice(0, q);
    const params = Object.fromEntries(new URLSearchParams(q === -1 ? '' : rest.slice(q + 1)));
    let intent = null;
    if (action === 'connect' && params.proto && params.host) {
      intent = { kind: 'connect', proto: params.proto, host: params.host };
      if (params.port) intent.port = Number(params.port);
      if (params.user) intent.user = params.user;
      if (params.path) intent.path = params.path;
      if (params.label) intent.label = params.label;
    } else if (action === 'local' && params.path) {
      intent = { kind: 'local', path: params.path };
    }
    if (intent) setTimeout(() => emit('skiff-uri', intent), 700);
  }
}
