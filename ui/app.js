'use strict';

const tauriApi = window.__TAURI__;
const tauriInvoke = tauriApi && tauriApi.core ? tauriApi.core.invoke : null;
const tauriListen = tauriApi && tauriApi.event ? tauriApi.event.listen : null;
const appIsTauri = !!tauriInvoke;

const DEMO_SOURCES = [
  { id: 'KuwoMusicClient', cn: '酷我音乐' },
  { id: 'KugouMusicClient', cn: '酷狗音乐' },
  { id: 'MiguMusicClient', cn: '咪咕音乐' },
  { id: 'NeteaseMusicClient', cn: '网易云音乐' },
  { id: 'QQMusicClient', cn: 'QQ音乐' },
  { id: 'QianqianMusicClient', cn: '千千音乐' },
];

const state = {
  sources: [],
  selected: new Set(['KuwoMusicClient', 'KugouMusicClient']),
  saveDir: '',
  songs: [],
  view: [],
  sortKey: null,
  sortDir: 1,
  busy: false,
  autoDownload: false,
  version: '',
  updateInfo: null,
  updateChecking: false,
  updateError: null,
  releases: [],
  releasesPage: 1,
  releasesHasMore: false,
  releasesLoading: false,
};

const $ = (id) => document.getElementById(id);

/* ---------- 初始化 ---------- */

async function init() {
  state.sources = appIsTauri ? await tauriInvoke('list_sources') : DEMO_SOURCES;
  state.saveDir = appIsTauri ? await tauriInvoke('default_dir') : 'D:\\demo\\已下载音乐';
  state.version = appIsTauri ? await tauriInvoke('app_version') : '1.0.0';
  $('save-dir').value = state.saveDir;
  $('version-label').textContent = `v${state.version}`;
  document.title = `🎵 音乐下载器 v${state.version}`;
  renderSources();
  bindEvents();
  if (tauriListen) {
    await tauriListen('dl-progress', (event) => onDownloadProgress(event.payload));
    await tauriListen('update-progress', (event) => onUpdateProgress(event.payload));
  }
  if (appIsTauri) {
    refreshUpdateInfo(true);
    // 启动时网络偶发失败，补一次静默重试
    setTimeout(() => {
      if (!state.updateInfo && !state.updateChecking) refreshUpdateInfo(true);
    }, 4000);
  }
}

function allSourcesSelected() {
  return state.sources.length > 0 && state.sources.every((s) => state.selected.has(s.id));
}

function updateSelectAllLabel() {
  const btn = $('select-all-sources');
  if (btn) btn.textContent = allSourcesSelected() ? '取消全选' : '全选';
}

function toggleAllSources() {
  if (allSourcesSelected()) state.selected.clear();
  else state.sources.forEach((s) => state.selected.add(s.id));
  renderSources();
}

function renderSources() {
  const box = $('source-list');
  box.innerHTML = '';
  for (const src of state.sources) {
    const label = document.createElement('label');
    label.className = 'chip' + (state.selected.has(src.id) ? ' checked' : '');
    const input = document.createElement('input');
    input.type = 'checkbox';
    input.checked = state.selected.has(src.id);
    input.addEventListener('change', () => {
      if (input.checked) state.selected.add(src.id);
      else state.selected.delete(src.id);
      label.classList.toggle('checked', input.checked);
      updateSelectAllLabel();
    });
    label.appendChild(input);
    label.appendChild(document.createTextNode(src.cn));
    box.appendChild(label);
  }
  updateSelectAllLabel();
}

function bindEvents() {
  $('browse').addEventListener('click', async () => {
    if (!appIsTauri) return;
    const dir = await tauriInvoke('pick_dir', { current: state.saveDir });
    if (dir) {
      state.saveDir = dir;
      $('save-dir').value = dir;
    }
  });

  $('auto-download').addEventListener('change', (e) => {
    state.autoDownload = e.target.checked;
  });

  $('select-all-sources').addEventListener('click', toggleAllSources);
  $('update-entry').addEventListener('click', openUpdateCenter);
  $('uc-close').addEventListener('click', closeUpdateCenter);
  $('uc-check').addEventListener('click', () => refreshUpdateInfo(false));
  $('uc-update-now').addEventListener('click', startUpdate);
  $('uc-site').addEventListener('click', () => {
    const url =
      (state.updateInfo && state.updateInfo.htmlUrl) ||
      'https://github.com/dgkm520/musicDownload/releases';
    if (appIsTauri) tauriInvoke('open_url', { url }).catch(() => {});
    else window.open(url, '_blank');
  });

  $('search-btn').addEventListener('click', doSearch);
  $('search-input').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') doSearch();
  });

  $('download-btn').addEventListener('click', () => {
    const songs = songsByScope($('download-scope').value);
    if (!songs.length) return toast('没有符合条件的歌曲，请检查是否已勾选！');
    downloadSongs(songs, true);
  });

  document.querySelectorAll('thead th[data-sort]').forEach((th) => {
    th.addEventListener('click', () => toggleSort(th.dataset.sort));
  });

  $('results-body').addEventListener('contextmenu', (e) => {
    const tr = e.target.closest('tr');
    if (!tr) return;
    e.preventDefault();
    openContextMenu(Number(tr.dataset.idx), e.clientX, e.clientY);
  });

  document.addEventListener('click', () => hideContextMenu());
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      hideContextMenu();
      if (!$('update-center').classList.contains('hidden')) closeUpdateCenter();
    }
  });
  window.addEventListener('blur', hideContextMenu);
}

/* ---------- 搜索 ---------- */

async function doSearch() {
  if (state.busy) return;
  const keyword = $('search-input').value.trim();
  if (!keyword) return toast('请输入你要搜索的关键词！');
  if (!state.selected.size) return toast('请至少选择一个音乐来源！');

  const mode = $('search-mode').value;
  const limit = Math.max(1, Math.min(100, Number($('limit').value) || 10));

  state.busy = true;
  const btn = $('search-btn');
  btn.disabled = true;
  btn.textContent = '搜索中...';
  showProgress('正在全网搜罗音乐，请稍候...', '');

  try {
    const response = appIsTauri
      ? await tauriInvoke('search', {
          args: { sources: [...state.selected], keyword, limit, mode },
        })
      : demoSearch(keyword, limit);

    hideProgress();
    loadResults(response.results);

    if (state.autoDownload && state.songs.length) {
      const all = songsByScope('all');
      downloadSongs(all, false);
    } else {
      const notes = [];
      for (const r of response.results) {
        if (r.error) notes.push(`${r.cn}：${r.error}`);
      }
      const extra = notes.length ? `\n\n各音源情况：\n${notes.join('\n')}` : '';
      showInfo('搜索完毕', `🎉 搜索完成！共找到 ${state.songs.length} 首歌曲。${extra}`);
    }
  } catch (err) {
    hideProgress();
    showInfo('错误', `搜索失败：${err}`);
  } finally {
    state.busy = false;
    btn.disabled = false;
    btn.textContent = '🔍 立即搜索';
  }
}

function demoSearch(keyword, limit) {
  const results = [];
  for (const id of state.selected) {
    const meta = state.sources.find((s) => s.id === id);
    const songs = [];
    for (let i = 0; i < Math.min(limit, 5); i++) {
      songs.push({
        source: id,
        songName: `${keyword} 示例歌曲 ${i + 1}`,
        singers: '示例歌手',
        album: '示例专辑',
        ext: i % 2 ? 'flac' : 'mp3',
        fileSize: `${(5 + i).toFixed(2)} MB`,
        fileSizeBytes: (5 + i) * 1024 * 1024,
        duration: `03:${String(20 + i).padStart(2, '0')}`,
        durationS: 200 + i,
        coverUrl: '',
        downloadUrl: '',
        identifier: `demo-${i}`,
      });
    }
    results.push({ source: id, cn: meta ? meta.cn : id, songs, error: null });
  }
  return { results };
}

function loadResults(results) {
  state.songs = [];
  for (const r of results || []) {
    for (const song of r.songs || []) {
      song._cn = r.cn;
      song._checked = false;
      state.songs.push(song);
    }
  }
  state.sortKey = null;
  state.sortDir = 1;
  renderTable();
}

/* ---------- 表格 ---------- */

function toggleSort(key) {
  if (state.sortKey === key) {
    state.sortDir = -state.sortDir;
  } else {
    state.sortKey = key;
    state.sortDir = 1;
  }
  renderTable();
}

function sortValue(song, key) {
  switch (key) {
    case 'size': return song.fileSizeBytes || 0;
    case 'duration': return song.durationS || 0;
    case 'format': return (song.ext || '').toLowerCase();
    case 'source': return song._cn || '';
    case 'singers': return song.singers || '';
    case 'album': return song.album || '';
    default: return song.songName || '';
  }
}

function buildView() {
  const view = state.songs.slice();
  if (state.sortKey) {
    view.sort((a, b) => {
      const va = sortValue(a, state.sortKey);
      const vb = sortValue(b, state.sortKey);
      let cmp;
      if (typeof va === 'number' && typeof vb === 'number') cmp = va - vb;
      else cmp = String(va).localeCompare(String(vb), 'zh-CN');
      return cmp * state.sortDir;
    });
  }
  state.view = view;
}

function renderTable() {
  buildView();
  const body = $('results-body');
  body.innerHTML = '';

  document.querySelectorAll('thead th').forEach((th) => {
    th.classList.remove('sorted-asc', 'sorted-desc');
    if (th.dataset.sort === state.sortKey) {
      th.classList.add(state.sortDir > 0 ? 'sorted-asc' : 'sorted-desc');
    }
  });

  const fragment = document.createDocumentFragment();
  state.view.forEach((song, idx) => {
    const tr = document.createElement('tr');
    tr.dataset.idx = String(idx);
    if (song._checked) tr.classList.add('selected');

    const tdCheck = document.createElement('td');
    const checkbox = document.createElement('input');
    checkbox.type = 'checkbox';
    checkbox.checked = !!song._checked;
    checkbox.addEventListener('change', () => {
      song._checked = checkbox.checked;
      tr.classList.toggle('selected', checkbox.checked);
      updateCount();
    });
    tdCheck.appendChild(checkbox);

    const tdCover = document.createElement('td');
    if (song.coverUrl) {
      const img = document.createElement('img');
      img.className = 'cover';
      img.loading = 'lazy';
      img.referrerPolicy = 'no-referrer';
      img.src = song.coverUrl;
      img.addEventListener('error', () => {
        const fb = document.createElement('div');
        fb.className = 'cover-fallback';
        fb.textContent = '🎵';
        img.replaceWith(fb);
      });
      tdCover.appendChild(img);
    } else {
      const fb = document.createElement('div');
      fb.className = 'cover-fallback';
      fb.textContent = '🎵';
      tdCover.appendChild(fb);
    }

    tr.appendChild(tdCheck);
    tr.appendChild(tdCover);
    tr.appendChild(cell(song.songName, 'name'));
    tr.appendChild(cell(song.singers, 'singers'));
    tr.appendChild(cell(song.album, 'album'));
    tr.appendChild(cell((song.ext || '').toUpperCase(), ''));
    tr.appendChild(cell(song.fileSize || '', ''));
    tr.appendChild(cell(song.duration || '', ''));
    tr.appendChild(cell(song._cn || '', ''));
    fragment.appendChild(tr);
  });
  body.appendChild(fragment);

  $('empty-hint').classList.toggle('hidden', state.view.length > 0);
  $('download-btn').disabled = state.view.length === 0;
  updateCount();
}

function cell(text, cls) {
  const td = document.createElement('td');
  if (cls) td.className = cls;
  td.textContent = text || '';
  td.title = text || '';
  return td;
}

function updateCount() {
  const total = state.songs.length;
  const checked = state.songs.filter((s) => s._checked).length;
  $('result-count').textContent = total ? `共 ${total} 首，已勾选 ${checked} 首` : '';
}

function songsByScope(scope) {
  return state.songs.filter((s) => {
    if (scope === 'all') return true;
    if (scope === 'checked') return !!s._checked;
    return !s._checked;
  });
}

/* ---------- 右键菜单 ---------- */

function openContextMenu(viewIdx, x, y) {
  const song = state.view[viewIdx];
  if (!song) return;
  state.rightClickSong = song;
  const menu = $('context-menu');
  menu.innerHTML = '';

  const dl = document.createElement('div');
  dl.className = 'item';
  dl.textContent = `📥 下载：${song.songName} - ${song.singers}`;
  dl.addEventListener('click', () => {
    hideContextMenu();
    downloadSongs([song], true);
  });
  menu.appendChild(dl);
  menu.appendChild(sep());

  const all = document.createElement('div');
  all.className = 'item';
  all.textContent = '☑️ 全选所有歌曲';
  all.addEventListener('click', () => {
    state.songs.forEach((s) => (s._checked = true));
    hideContextMenu();
    renderTable();
  });
  menu.appendChild(all);

  const none = document.createElement('div');
  none.className = 'item';
  none.textContent = '🔲 取消全选';
  none.addEventListener('click', () => {
    state.songs.forEach((s) => (s._checked = false));
    hideContextMenu();
    renderTable();
  });
  menu.appendChild(none);

  menu.classList.remove('hidden');
  const rect = menu.getBoundingClientRect();
  menu.style.left = `${Math.min(x, window.innerWidth - rect.width - 8)}px`;
  menu.style.top = `${Math.min(y, window.innerHeight - rect.height - 8)}px`;
}

function sep() {
  const div = document.createElement('div');
  div.className = 'sep';
  return div;
}

function hideContextMenu() {
  $('context-menu').classList.add('hidden');
}

/* ---------- 下载 ---------- */

async function downloadSongs(songs, needConfirm) {
  if (!songs.length) return;
  if (state.busy) return;

  if (needConfirm) {
    const ok = await showConfirm(
      '确认下载',
      `确定要下载选中的 ${songs.length} 首歌曲吗？\n保存目录：${state.saveDir}`
    );
    if (!ok) return;
  }

  state.busy = true;
  showProgress(`正在处理 ${songs.length} 首歌曲...`, state.saveDir, songs.length / songs.length);
  let success = 0;
  let failed = [];
  try {
    if (appIsTauri) {
      const result = await tauriInvoke('download', { songs, dir: state.saveDir });
      success = result.success;
      failed = result.failed || [];
    } else {
      await new Promise((r) => setTimeout(r, 900));
      success = songs.length;
    }
  } catch (err) {
    hideProgress();
    state.busy = false;
    showInfo('错误', `❌ 下载失败：${err}`);
    return;
  }
  hideProgress();
  state.busy = false;

  let body = `✅ 成功提取 ${success} 首歌曲！\n已保存在：${state.saveDir}`;
  if (failed.length) {
    body += `\n\n失败 ${failed.length} 首：\n${failed.slice(0, 12).join('\n')}`;
    if (failed.length > 12) body += `\n… 其余 ${failed.length - 12} 首略`;
  }
  showInfo('下载完成', body);
}

function onDownloadProgress(payload) {
  if (!payload) return;
  const card = $('progress-card');
  if (card.classList.contains('hidden')) return;
  const bar = $('progress-bar');
  bar.classList.remove('indeterminate');
  bar.style.width = `${(payload.done / Math.max(1, payload.total)) * 100}%`;
  $('progress-detail').textContent = `${payload.done}/${payload.total}  ${payload.current}`;
}

/* ---------- 在线更新 ---------- */

function formatMb(bytes) {
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
}

function onUpdateProgress(payload) {
  if (!payload) return;
  const card = $('progress-card');
  if (card.classList.contains('hidden')) return;
  const bar = $('progress-bar');
  bar.classList.remove('indeterminate');
  const percent = payload.total > 0 ? (payload.downloaded / payload.total) * 100 : 0;
  bar.style.width = `${percent}%`;
  $('progress-detail').textContent =
    payload.total > 0
      ? `${formatMb(payload.downloaded)} / ${formatMb(payload.total)}（${percent.toFixed(1)}%）`
      : formatMb(payload.downloaded);
}

function escapeHtml(text) {
  return String(text).replace(/[&<>"']/g, (c) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  }[c]));
}

function formatDate(iso) {
  return (iso || '').slice(0, 10);
}

function inlineMarkdown(text) {
  return escapeHtml(text)
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
}

function renderMarkdown(markdown) {
  const lines = String(markdown).split('\n');
  const out = [];
  let inList = false;
  let inCode = false;
  let codeLines = [];
  const closeList = () => {
    if (inList) {
      out.push('</ul>');
      inList = false;
    }
  };
  for (const raw of lines) {
    const line = raw.replace(/\s+$/, '');
    if (line.startsWith('```')) {
      if (inCode) {
        out.push(`<pre>${escapeHtml(codeLines.join('\n'))}</pre>`);
        codeLines = [];
        inCode = false;
      } else {
        closeList();
        inCode = true;
      }
      continue;
    }
    if (inCode) {
      codeLines.push(raw);
      continue;
    }
    if (!line.trim()) {
      closeList();
      continue;
    }
    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (heading) {
      closeList();
      const level = Math.min(heading[1].length + 2, 6);
      out.push(`<h${level}>${inlineMarkdown(heading[2])}</h${level}>`);
      continue;
    }
    const item = line.match(/^[-*]\s+(.*)$/);
    if (item) {
      if (!inList) {
        out.push('<ul>');
        inList = true;
      }
      out.push(`<li>${inlineMarkdown(item[1])}</li>`);
      continue;
    }
    closeList();
    out.push(`<p>${inlineMarkdown(line)}</p>`);
  }
  closeList();
  if (inCode) out.push(`<pre>${escapeHtml(codeLines.join('\n'))}</pre>`);
  return out.join('');
}

function renderUpdateEntry() {
  const btn = $('update-entry');
  const label = $('update-label');
  btn.classList.remove('has-update', 'checking');
  if (state.updateChecking) {
    btn.classList.add('checking');
    label.classList.add('hidden');
    btn.title = '正在检查更新…';
    return;
  }
  const info = state.updateInfo;
  if (info && info.hasUpdate) {
    btn.classList.add('has-update');
    label.textContent = `发现新版本 ${info.latest}`;
    label.classList.remove('hidden');
    btn.title = `点击查看更新（当前 v${info.current}）`;
    return;
  }
  label.classList.add('hidden');
  if (info) btn.title = `已是最新版本 v${info.current}`;
  else if (state.updateError) btn.title = '检查更新失败，点击重试';
  else btn.title = '检查更新';
}

async function refreshUpdateInfo(silent) {
  if (!appIsTauri) return null;
  state.updateChecking = true;
  renderUpdateEntry();
  try {
    const info = await tauriInvoke('check_update');
    state.updateInfo = info;
    state.updateError = null;
    if (!silent) {
      toast(info.hasUpdate ? `发现新版本 ${info.latest}` : `已是最新版本 v${info.current}`);
    }
    return info;
  } catch (err) {
    state.updateError = String(err);
    if (!silent) showInfo('检查更新失败', String(err));
    return null;
  } finally {
    state.updateChecking = false;
    renderUpdateEntry();
    renderUpdateCenterHeader();
  }
}

function openUpdateCenter() {
  $('overlay').classList.remove('hidden');
  $('progress-card').classList.add('hidden');
  $('modal').classList.add('hidden');
  $('update-center').classList.remove('hidden');
  renderUpdateCenterHeader();
  loadReleases(true);
  refreshUpdateInfo(true);
}

function closeUpdateCenter() {
  $('update-center').classList.add('hidden');
  if (
    $('modal').classList.contains('hidden') &&
    $('progress-card').classList.contains('hidden')
  ) {
    $('overlay').classList.add('hidden');
  }
}

function renderUpdateCenterHeader() {
  const info = state.updateInfo;
  const badge = $('uc-badge');
  const nowBtn = $('uc-update-now');
  if (info && info.hasUpdate) {
    badge.textContent = '1 项可用更新';
    badge.classList.remove('hidden');
    nowBtn.textContent = `立即更新到 ${info.latest}`;
    nowBtn.classList.remove('hidden');
  } else {
    badge.classList.add('hidden');
    nowBtn.classList.add('hidden');
  }
}

async function loadReleases(reset) {
  if (!appIsTauri) {
    $('uc-list').innerHTML = '<div class="uc-empty">浏览器预览模式不加载更新日志</div>';
    return;
  }
  if (state.releasesLoading) return;
  state.releasesLoading = true;
  if (reset) {
    state.releases = [];
    state.releasesPage = 1;
    state.releasesHasMore = false;
    $('uc-list').innerHTML = '<div class="uc-empty">加载中...</div>';
  }
  const page = reset ? 1 : state.releasesPage;
  try {
    const res = await tauriInvoke('list_releases', { page });
    state.releases = reset ? res.entries : state.releases.concat(res.entries);
    state.releasesHasMore = !!res.hasMore;
    state.releasesPage = page + 1;
    renderReleases();
  } catch (err) {
    $('uc-list').innerHTML = `<div class="uc-empty">加载更新日志失败：${escapeHtml(String(err))}</div>`;
  } finally {
    state.releasesLoading = false;
  }
}

function renderReleases() {
  const list = $('uc-list');
  list.innerHTML = '';
  if (!state.releases.length) {
    list.innerHTML = '<div class="uc-empty">暂无更新日志</div>';
    return;
  }
  for (const rel of state.releases) {
    const item = document.createElement('div');
    item.className = 'uc-item';

    const head = document.createElement('div');
    head.className = 'uc-item-head';

    const tag = document.createElement('span');
    tag.className = 'uc-tag';
    tag.textContent = rel.tag || rel.name;
    head.appendChild(tag);

    const isLatest =
      rel.isLatest || (state.updateInfo && rel.tag === state.updateInfo.latest);
    if (isLatest) {
      const badge = document.createElement('span');
      badge.className = 'uc-new';
      badge.textContent = 'NEW';
      head.appendChild(badge);
    }

    const date = document.createElement('span');
    date.className = 'uc-date';
    date.textContent = rel.publishedAt ? `发布于 ${formatDate(rel.publishedAt)}` : '';
    head.appendChild(date);

    const chev = document.createElement('span');
    chev.className = 'uc-chev';
    chev.textContent = '▾';
    head.appendChild(chev);

    head.addEventListener('click', () => item.classList.toggle('expanded'));

    const notes = document.createElement('div');
    notes.className = 'uc-notes';
    notes.innerHTML = renderMarkdown(rel.notes || '暂无更新说明');

    item.appendChild(head);
    item.appendChild(notes);
    list.appendChild(item);
  }

  if (state.releasesHasMore) {
    const more = document.createElement('button');
    more.className = 'uc-more';
    more.textContent = '加载更多';
    more.addEventListener('click', () => loadReleases(false));
    list.appendChild(more);
  }
}

async function startUpdate() {
  const info = state.updateInfo;
  if (!info || !info.hasUpdate) {
    toast('已是最新版本');
    return;
  }
  if (!info.assetUrl) {
    showInfo('无法更新', '该版本没有适用于当前系统的安装包。');
    return;
  }
  const body = `${info.notes || '暂无更新说明'}\n\n是否立即下载并安装？`;
  if (!(await showConfirm(`更新到 ${info.latest}`, body))) return;
  closeUpdateCenter();
  showProgress(`正在下载 ${info.latest}...`, '');
  try {
    const path = await tauriInvoke('download_update', {
      url: info.assetUrl,
      name: info.assetName,
    });
    hideProgress();
    const result = await tauriInvoke('install_update', { path });
    if (result === 'opened-dmg') {
      showInfo('更新已下载', '已打开安装镜像。请将 MusicDownload 拖入「应用程序」并替换旧版本。');
    } else {
      showInfo('更新中', '安装包已就绪，应用即将重启完成更新。');
    }
  } catch (err) {
    hideProgress();
    showInfo('更新失败', String(err));
  }
}

/* ---------- 弹窗 ---------- */

let modalResolve = null;

function showInfo(title, body) {
  openModal(title, body, false);
}

function showConfirm(title, body) {
  return new Promise((resolve) => {
    modalResolve = resolve;
    openModal(title, body, true);
  });
}

function openModal(title, body, withCancel) {
  $('overlay').classList.remove('hidden');
  $('progress-card').classList.add('hidden');
  $('update-center').classList.add('hidden');
  $('modal').classList.remove('hidden');
  $('modal-title').textContent = title;
  $('modal-body').textContent = body;
  $('modal-cancel').classList.toggle('hidden', !withCancel);
  $('modal-ok').textContent = withCancel ? '确定' : '知道了';
}

function closeModal(result) {
  $('modal').classList.add('hidden');
  $('overlay').classList.add('hidden');
  if (modalResolve) {
    const fn = modalResolve;
    modalResolve = null;
    fn(result);
  }
}

$('modal-ok').addEventListener('click', () => closeModal(true));
$('modal-cancel').addEventListener('click', () => closeModal(false));

function showProgress(title, dir) {
  $('overlay').classList.remove('hidden');
  $('modal').classList.add('hidden');
  $('update-center').classList.add('hidden');
  $('progress-card').classList.remove('hidden');
  $('progress-title').textContent = title;
  $('progress-dir').textContent = dir ? `保存到：${dir}` : '';
  $('progress-detail').textContent = '';
  const bar = $('progress-bar');
  bar.classList.add('indeterminate');
  bar.style.width = '0%';
}

function hideProgress() {
  $('progress-card').classList.add('hidden');
  if (
    $('modal').classList.contains('hidden') &&
    $('update-center').classList.contains('hidden')
  ) {
    $('overlay').classList.add('hidden');
  }
}

let toastTimer = null;
function toast(text) {
  const el = $('toast');
  el.textContent = text;
  el.classList.remove('hidden');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.add('hidden'), 2600);
}

init().catch((err) => {
  console.error(err);
  document.body.insertAdjacentHTML(
    'beforeend',
    `<pre style="position:fixed;left:16px;bottom:16px;color:#b91c1c;font-size:12px;">初始化失败：${err}</pre>`
  );
});
