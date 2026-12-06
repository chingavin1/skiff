<script>
  import Pane from './lib/Pane.svelte';

  const sessions = [
    { name: 'nas.home', kind: 'SFTP', dot: '#28c840', active: true },
    { name: 'office-nas', kind: 'SMB', dot: '#0a84ff', active: false },
    { name: 'cloud', kind: 'WebDAV', dot: '#febc2e', active: false },
    { name: 'backup.lan', kind: 'FTPS', dot: '#98989d', active: false },
  ];

  const local = {
    path: '~/Downloads',
    files: [
      { name: 'Projects', dir: true, size: '—', modified: 'Dec 4, 09:12' },
      { name: 'skiff-0.1.0.dmg', dir: false, size: '38.2 MB', modified: 'Dec 5, 21:40' },
      { name: 'invoice-2294.pdf', dir: false, size: '182 KB', modified: 'Dec 3, 14:02' },
      { name: 'wallpaper.png', dir: false, size: '4.1 MB', modified: 'Nov 28, 08:31' },
      { name: 'notes.txt', dir: false, size: '2 KB', modified: 'Sep 2, 19:55' },
    ],
  };

  const remote = {
    path: '/volume1/media',
    files: [
      { name: 'photos', dir: true, size: '—', modified: 'Dec 1, 18:22' },
      { name: 'movies', dir: true, size: '—', modified: 'Nov 20, 11:07' },
      { name: 'backups', dir: true, size: '—', modified: 'Nov 15, 03:00' },
      { name: 'ubuntu-24.01.iso', dir: false, size: '5.7 GB', modified: 'Oct 19, 10:44' },
      { name: 'checksums.txt', dir: false, size: '1 KB', modified: 'Oct 19, 10:51' },
    ],
  };

  const transfers = [
    { name: 'ubuntu-24.01.iso', dir: '↑ to /volume1/iso', pct: 62, speed: '118 MB/s' },
    { name: 'photo-roll.zip', dir: '↓ from /volume1/photos', pct: 12, speed: 'paused' },
  ];

  let queueOpen = $state(true);
</script>

<div class="window">
  <div class="titlebar">
    <span class="lights"><i class="light c"></i><i class="light m"></i><i class="light z"></i></span>
    <span class="title">Skiff — nas.home</span>
    <button class="tbtn" title="Transfers" onclick={() => (queueOpen = !queueOpen)}>⇅</button>
  </div>

  <div class="body">
    <aside class="sidebar">
      <div class="side-h">Servers</div>
      {#each sessions as s}
        <div class="side-item" class:active={s.active}>
          <span class="dot" style:background={s.dot}></span>
          <span>{s.name}</span>
          <span class="kind">{s.kind}</span>
        </div>
      {/each}
      <div class="side-h">Local</div>
      <div class="side-item">~/Downloads</div>
      <div class="side-item">~/Projects</div>
    </aside>

    <main class="main">
      <div class="toolbar">
        <button class="tbtn" title="Back">‹</button>
        <button class="tbtn" title="Forward">›</button>
        <button class="tbtn" title="Up">↑</button>
        <span class="crumbs">Macintosh HD ▸ <b>nas.home</b> ▸ volume1 ▸ media</span>
        <button class="tbtn" title="Search">⌕</button>
        <button class="tbtn" title="View">▤</button>
      </div>

      <div class="panes">
        <Pane title="Local" data={local} />
        <div class="splitter"></div>
        <Pane title="Remote · nas.home" data={remote} />
      </div>

      {#if queueOpen}
        <div class="queue">
          <div class="queue-head">Transfers <span class="count">{transfers.length}</span></div>
          {#each transfers as t}
            <div class="qrow">
              <span>{t.name}</span>
              <span class="qdir">{t.dir}</span>
              <span class="bar"><i style:width={t.pct + '%'}></i></span>
              <span class="qspeed">{t.speed}</span>
            </div>
          {/each}
        </div>
      {/if}

      <div class="status">
        <span>10 items</span>
        <span>2 transfers</span>
        <span>118.4 MB/s</span>
        <span class="spacer"></span>
        <span>SFTP · russh 0.66</span>
        <span class="badge">skeleton — mock data</span>
      </div>
    </main>
  </div>
</div>
