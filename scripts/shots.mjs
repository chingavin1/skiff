// Screenshot driver for README/docs images — runs the mock UI (?mock=1)
// in headless Chromium and captures each state. Lives outside the repo
// tree (target-c/shots) on purpose; outputs land in docs/screenshots/.
import puppeteer from 'puppeteer-core';
import fs from 'fs';

const URL = 'http://localhost:8123/?mock=1';
const OUT = '/work/docs/screenshots';
const EXE = ['/usr/lib64/chromium-browser/headless_shell', '/usr/bin/chromium-headless', '/usr/bin/chromium', '/usr/bin/chromium-browser']
  .find((p) => fs.existsSync(p));
if (!EXE) { console.error('NO_CHROMIUM'); process.exit(2); }
console.log('EXE', EXE);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await puppeteer.launch({
  executablePath: EXE,
  args: ['--no-sandbox', '--disable-dev-shm-usage', '--hide-scrollbars',
         '--force-color-profile=srgb', '--font-render-hinting=none'],
});
const page = await browser.newPage();
await page.setViewport({ width: 1440, height: 900, deviceScaleFactor: 1 });
page.on('pageerror', (e) => {
  const s = String(e);
  if (!s.includes('effect_update_depth')) console.log('PAGE_ERR:', s.slice(0, 200));
});

async function shot(name) {
  const p = `${OUT}/${name}.png`;
  await page.screenshot({ path: p });
  console.log('SHOT', name, fs.statSync(p).size);
}

async function clickText(scope, text) {
  return page.evaluate((scope, text) => {
    const root = document.querySelector(scope) || document;
    const btns = [...root.querySelectorAll('button')].filter((b) => b.offsetParent !== null);
    const el = btns.find((b) => b.textContent.includes(text));
    if (el) { el.click(); return el.textContent.trim().slice(0, 40); }
    return null;
  }, scope, text);
}

// Fill dialog inputs by their unique placeholders (Svelte bind:value needs
// an 'input' event after setting .value).
async function fillDialog(vals) {
  return page.evaluate((vals) => {
    const byPh = {};
    document.querySelectorAll('.modal-backdrop input').forEach((i) => {
      if (i.placeholder) byPh[i.placeholder] = i;
    });
    const filled = [];
    for (const [ph, text] of Object.entries(vals)) {
      const input = byPh[ph];
      if (input) {
        input.value = text;
        input.dispatchEvent(new Event('input', { bubbles: true }));
        filled.push(ph);
      }
    }
    return filled;
  }, vals);
}

// vite dev keeps an HMR websocket open, so never wait for networkidle.
await page.goto(URL, { waitUntil: 'domcontentloaded', timeout: 30000 });
await sleep(1500);

// ---- connect-dialog.png (with the new Proxy field filled)
console.log('side-add:', await clickText('body', 'New connection'));
await sleep(500);
console.log('filled:', await fillDialog({
  'my-nas': 'skiff demo',
  '192.168.1.10': '192.168.1.50',
  'anonymous': 'demo',
  'socks5://127.0.0.1:1080': 'socks5://127.0.0.1:1080',
}));
await sleep(300);
await shot('connect-dialog');
console.log('cancel:', await clickText('.modal-backdrop', 'Cancel'));
await sleep(400);

// ---- hero.png (connected dual pane via saved session)
console.log('side-item:', await page.evaluate(() => {
  const el = document.querySelector('.side-item');
  if (el) { el.click(); return el.textContent.trim().slice(0, 40); }
  return null;
}));
await sleep(1800);
console.log('rows:', await page.evaluate(() => document.querySelectorAll('.row').length));
await shot('hero');

// ---- context-menu.png (right-click a remote file row)
console.log('ctx row:', await page.evaluate(() => {
  const r = [...document.querySelectorAll('.row')].find((x) => x.textContent.includes('install.sh'));
  if (!r) return false;
  const rect = r.getBoundingClientRect();
  r.dispatchEvent(new MouseEvent('contextmenu', {
    bubbles: true, cancelable: true, clientX: rect.left + 140, clientY: rect.top + 8,
  }));
  return true;
}));
await sleep(500);
console.log('ctx visible:', await page.evaluate(() => !!document.querySelector('.ctx')));
await shot('context-menu');

// ---- transfers.png (menu Download → mid-ramp progress, Limit/Verify visible)
console.log('dl item:', await clickText('.ctx', 'Download'));
await sleep(2600);
console.log('queue:', await page.evaluate(() => {
  const rows = [...document.querySelectorAll('.qrow')].filter((r) => !r.className.includes('empty'));
  if (!rows.length) return 'NO-ITEMS';
  return 'ITEMS=' + rows.length + ': ' + rows.map((r) => r.textContent.replace(/\s+/g, ' ').trim().slice(0, 70)).join(' | ');
}));
await shot('transfers');

// ---- tabs.png (second connection → two tabs)
console.log('tnew:', await page.evaluate(() => {
  const b = document.querySelector('button[title*="New connection"]');
  if (b) { b.click(); return true; }
  return false;
}));
await sleep(500);
console.log('filled2:', await fillDialog({ '192.168.1.10': '192.168.1.51', 'anonymous': 'demo2' }));
console.log('connect:', await clickText('.modal-backdrop', 'Connect'));
await sleep(1800);
console.log('tabs:', await page.evaluate(() => document.querySelectorAll('.tab').length));
await shot('tabs');

// ---- settings.png (gear → settings modal)
console.log('gear:', await page.evaluate(() => {
  const b = document.querySelector('button[title="Settings"]');
  if (b) { b.click(); return true; }
  return false;
}));
await sleep(600);
console.log('settings modal:', await page.evaluate(() => document.body.textContent.includes('Editor command')));
await shot('settings');

// ---- sync.png (compare panel → Synchronize modal, two-way dry-run)
console.log('close settings:', await clickText('.modal-backdrop', 'Cancel'));
await sleep(400);
console.log('tab1:', await page.evaluate(() => {
  const t = document.querySelectorAll('.tab')[0];
  if (t) { t.click(); return true; }
  return false;
}));
await sleep(600);
console.log('cmp toggle:', await page.evaluate(() => {
  const b = document.querySelector('button[title*="Compare the two panes"]');
  if (b) { b.click(); return true; }
  return false;
}));
await sleep(900);
console.log('cmp rows:', await page.evaluate(() => document.querySelectorAll('.cmppanel .qrow').length));
console.log('sync btn:', await clickText('.cmppanel', 'Synchronize'));
await sleep(900);
console.log('sync modal:', await page.evaluate(() => {
  const m = document.querySelector('.syncmodal');
  return m ? m.textContent.replace(/\s+/g, ' ').trim().slice(0, 240) : 'NO-MODAL';
}));
await shot('sync');
console.log('mode switch:', await page.evaluate(() => {
  const r = document.querySelectorAll('.syncmodes input')[0];
  if (r) { r.click(); return r.value; }
  return null;
}));
await sleep(800);
console.log('mirror preview:', await page.evaluate(() => {
  const m = document.querySelector('.syncmodal');
  return m ? m.textContent.replace(/\s+/g, ' ').trim().slice(0, 220) : 'NO-MODAL';
}));
await shot('sync-mirror');
console.log('apply:', await clickText('.syncmodal', 'Apply plan'));
await sleep(1600);
console.log('after apply:', await page.evaluate(() => {
  const rows = [...document.querySelectorAll('.qrow')].filter((r) => !r.className.includes('empty'));
  return 'QUEUE=' + rows.length + ': ' + rows.map((r) => r.textContent.replace(/\s+/g, ' ').trim().slice(0, 44)).join(' | ');
}));
await shot('sync-applied');

// ---- editor.png (M5.2 built-in editor: open, type, dirty-arm, discard)
console.log('ctx row2:', await page.evaluate(() => {
  const r = [...document.querySelectorAll('.row')].find((x) => x.textContent.includes('install.sh'));
  if (!r) return false;
  const rect = r.getBoundingClientRect();
  r.dispatchEvent(new MouseEvent('contextmenu', {
    bubbles: true, cancelable: true, clientX: rect.left + 140, clientY: rect.top + 8,
  }));
  return true;
}));
await sleep(500);
console.log('edit item:', await clickText('.ctx', 'Edit in editor'));
await sleep(900);
console.log('editor modal:', await page.evaluate(() => {
  const m = document.querySelector('.editormodal');
  if (!m) return 'NO-MODAL';
  const ta = m.querySelector('.editarea');
  const g = m.querySelector('.gutter');
  return 'ta=' + (ta ? ta.value.length + 'ch' : 'none')
    + ' gutter=' + (g ? g.textContent.trim().split('\n').length + 'lines' : 'none')
    + ' | ' + m.textContent.replace(/\s+/g, ' ').trim().slice(0, 110);
}));
console.log('type:', await page.evaluate(() => {
  const ta = document.querySelector('.editarea');
  if (!ta) return false;
  ta.value = ta.value + '# edited in app\n';
  ta.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
}));
await sleep(400);
console.log('dirty state:', await page.evaluate(() => {
  const m = document.querySelector('.editormodal');
  if (!m) return 'NO-MODAL';
  return (m.textContent.includes('· edited') ? 'EDITED-BADGE ' : '')
    + (m.textContent.includes('Discard edits?') ? 'ARMED' : 'PLAIN');
}));
await shot('editor');
console.log('discard1 (arms):', await clickText('.editormodal', 'Discard edits?'));
await sleep(300);
console.log('discard2 (confirm):', await clickText('.editormodal', 'Discard'));
await sleep(700);
console.log('editor closed:', await page.evaluate(() => !document.querySelector('.editormodal')));

// --- M6.5 queue restore banner ---
const ru = page.url().split('?')[0] + '?mock=1&restore=1';
await page.goto(ru);
await sleep(900);
console.log('restore banner:', await page.evaluate(() => {
  const el = [...document.querySelectorAll('.qrow')].find((r) => r.textContent.includes('unfinished transfer'));
  return el ? el.textContent.replace(/\s+/g, ' ').trim().slice(0, 95) : 'NONE';
}));
await shot('restore');
console.log('resume click:', await clickText('.queue', 'Resume'));
await sleep(900);
console.log('restored items:', await page.evaluate(() => {
  const rows = [...document.querySelectorAll('.qrow .qname')].map((n) => n.textContent.trim());
  return rows.filter((t) => t.includes('ubuntu-24.04.iso') || t.includes('notes.txt')).join(' | ') || 'NONE';
}));
// discard path: reload with the offer again, then Discard
await page.goto(ru.toString());
await sleep(900);
console.log('discard click:', await clickText('.queue', 'Discard'));
await sleep(500);
console.log('banner gone:', await page.evaluate(() => ![...document.querySelectorAll('.qrow')].some((r) => r.textContent.includes('unfinished transfer'))));

// --- M6.4 session groups + drag reorder ---
console.log('sidebar groups:', await page.evaluate(() => {
  const gh = [...document.querySelectorAll('.side-group')].map((g) => g.textContent.trim());
  const rows = [...document.querySelectorAll('.side-item')].map((r) => r.querySelectorAll('span')[1].textContent);
  return 'groups=[' + gh.join(',') + '] rows=[' + rows.join(',') + ']';
}));
await shot('sessions');
console.log('drag reorder:', await page.evaluate(() => {
  const rows = [...document.querySelectorAll('.side-item')];
  if (rows.length < 2) return 'NEED-2-ROWS';
  const ids = (els) => els.map((r) => r.querySelectorAll('span')[1].textContent).join(',');
  const before = ids(rows);
  rows[0].dispatchEvent(new Event('dragstart', { bubbles: true }));
  rows[1].dispatchEvent(new Event('dragover', { bubbles: true, cancelable: true }));
  rows[1].dispatchEvent(new Event('drop', { bubbles: true, cancelable: true }));
  return new Promise((res) => setTimeout(() => {
    res('before=[' + before + '] after=[' + ids([...document.querySelectorAll('.side-item')]) + ']');
  }, 300));
}));
console.log('dragover class cleared:', await page.evaluate(() => !document.querySelector('.side-item.dragover')));

// --- M6.6 sparkline ---
console.log('sparkline canvas:', await page.evaluate(() => { const c = document.querySelector('canvas.spark'); return c ? c.width + 'x' + c.height : 'NONE'; }));

// --- M7.3 accent + keymap + toolbar toggles ---
await page.evaluate(() => { const b = [...document.querySelectorAll('button')].find(x => x.textContent.trim() === '\u2699'); b?.click(); });
await sleep(300);
await page.evaluate(() => { const sw = [...document.querySelectorAll('.swatch')].find(x => x.title === '#bf5af2'); sw?.click(); });
console.log('accent var:', await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()));
await page.evaluate(() => { const b = [...document.querySelectorAll('.km-rec')].find(x => x.textContent.trim() === 'Record'); b?.click(); });
await page.keyboard.press('F4');
await sleep(200);
console.log('keymap row:', await page.evaluate(() => { const r = document.querySelector('.km-row'); return r ? r.textContent.replace(/\s+/g, ' ').trim() : 'NONE'; }));
await page.evaluate(() => { const l = [...document.querySelectorAll('.chkline')].find(x => x.textContent.includes('Synchronize')); const cb = l?.querySelector('input'); if (cb) { cb.checked = false; cb.dispatchEvent(new Event('input', { bubbles: true })); cb.dispatchEvent(new Event('change', { bubbles: true })); } });
await page.evaluate(() => { const b = [...document.querySelectorAll('.modal-actions button')].find(x => x.textContent.trim() === 'Save'); b?.click(); });
await sleep(400);
console.log('sync btn after save:', await page.evaluate(() => { const b = [...document.querySelectorAll('button')].find(x => x.textContent.includes('Synchronize')); return b ? (b.offsetParent === null ? 'hidden' : 'visible') : 'absent'; }));
await page.evaluate(() => { const b = [...document.querySelectorAll('button')].find(x => x.textContent.trim() === '\u2699'); b?.click(); });
await sleep(300);
console.log('toggle reloaded:', await page.evaluate(() => { const l = [...document.querySelectorAll('.chkline')].find(x => x.textContent.includes('Synchronize')); const cb = l?.querySelector('input'); return cb ? String(cb.checked) : 'NONE'; }));
await page.evaluate(() => { const b = [...document.querySelectorAll('.modal-actions button')].find(x => x.textContent.trim() === 'Cancel'); b?.click(); });

// --- M7.4 localization ---
await page.evaluate(() => { const b = [...document.querySelectorAll('button')].find(x => x.textContent.trim() === '\u2699'); b?.click(); });
await sleep(300);
await page.evaluate(() => { const sel = [...document.querySelectorAll('select')].find(x => [...x.options].some(o => o.value === 'de')); if (sel) { sel.value = 'de'; sel.dispatchEvent(new Event('change', { bubbles: true })); } });
await sleep(300);
console.log('german ui:', await page.evaluate(() => {
  const txt = document.body.textContent;
  return JSON.stringify({
    save: [...document.querySelectorAll('button')].some(b => b.textContent.trim() === 'Speichern'),
    servers: txt.includes('Server') && !txt.includes('Servers'),
    shortcuts: txt.includes('Tastaturkürzel'),
    langSelect: [...document.querySelectorAll('select')].some(x => x.value === 'de'),
  });
}));
await shot('settings-de');
// back to English so later runs start clean
await page.evaluate(() => { const sel = [...document.querySelectorAll('select')].find(x => [...x.options].some(o => o.value === 'en')); if (sel) { sel.value = 'en'; sel.dispatchEvent(new Event('change', { bubbles: true })); } });
await page.evaluate(() => { const b = [...document.querySelectorAll('.modal-actions button')].find(x => ['Cancel', 'Abbrechen'].includes(x.textContent.trim())); b?.click(); });

// --- M7.1 deep link (skiff:// protocol activation) ---
await page.goto(URL + '&uri=' + encodeURIComponent('skiff://connect?proto=ftp&host=demo.nas.local&port=2121&user=anonymous&label=Deep%20link'), { waitUntil: 'domcontentloaded', timeout: 30000 });
await sleep(2200);
console.log('deep link:', await page.evaluate(() => {
  const dlg = [...document.querySelectorAll('.modal')].find((m) => m.querySelector('h2'));
  const host = dlg && dlg.querySelector('input[placeholder="192.168.1.10"]');
  const proto = dlg && dlg.querySelector('select');
  return JSON.stringify({
    open: !!dlg,
    host: host ? host.value : null,
    proto: proto ? proto.value : null,
  });
}));
await shot('deep-link');

// --- M8.1 S3 connection dialog ---
await page.goto(URL, { waitUntil: 'domcontentloaded', timeout: 30000 });
await sleep(1200);
console.log('side-add:', await clickText('body', 'New connection'));
await sleep(500);
console.log('proto s3:', await page.evaluate(() => {
  const sel = document.querySelector('.modal-backdrop select');
  const opt = sel && [...sel.options].find((o) => o.value === 's3');
  if (!sel || !opt) return false;
  sel.value = 's3';
  sel.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
}));
await sleep(300);
console.log('s3 filled:', await fillDialog({ 'my-bucket': 'skiff-demo', 'us-east-1': 'eu-central-1' }));
console.log('s3 path-style box:', await page.evaluate(() => {
  const chk = [...document.querySelectorAll('.modal-backdrop input[type="checkbox"]')]
    .find((c) => c.offsetParent !== null && c.parentElement.textContent.includes('Path-style'));
  return !!chk;
}));
await shot('s3-connect');
console.log('cancel:', await clickText('.modal-backdrop', 'Cancel'));
await sleep(300);

await browser.close();
console.log('DONE');