<h1 align="center">MusicDownload</h1>

<p align="center">
  🇺🇸 <a href="./README_EN.md">English</a> | 🇨🇳 <a href="./README.md">简体中文</a>
</p>

<p align="center">
 <a href="https://github.com/dgkm520/musicDownload/releases"><img alt="GitHub Release" src="https://img.shields.io/github/v/release/dgkm520/musicDownload"></a>
 <a><img alt="GitHub Repo stars" src="https://img.shields.io/github/stars/dgkm520/musicDownload?style=flat"></a>
 <a><img alt="GitHub forks" src="https://img.shields.io/github/forks/dgkm520/musicDownload?style=flat"></a>
</p>

The Ultimate Music Downloader: Supports lossless audio downloads, batch downloading, one-click downloads, and playlist downloads.

Enables music search and downloading from major streaming platforms—including Kugou, Kuwo, QQ Music, NetEase Cloud Music, Migu, and others—with full support for downloading lossless audio files.

## Origin & Attribution (important)

> This repository is a clone of **[MrsEWE44/musicDownload](https://github.com/MrsEWE44/musicDownload)** with a **Rust rewrite**.
> The original project was modified from **[musicdl](https://github.com/CharlesPikachu/musicdl)** by **Zhenchao Jin (CharlesPikachu)**
> (WeChat official account: Charles的皮卡丘), based on its `musicdlgui.py` example.
>
> - Original project author: **MrsEWE44** — https://github.com/MrsEWE44/musicDownload
>   - Porting baseline: `master @ 4e46b11c0eec5b8f2d5947da07af0d7997005c2d` (2026-05-18)
> - Upstream library author: **CharlesPikachu** — https://github.com/CharlesPikachu/musicdl
>   - Porting baseline: **musicdl v2.14.2**, `@ e204b2e2c3592d577b8e8443a407a2819dc07882` (2026-11-20)
> - License: **PolyForm Noncommercial License 1.0.0** (noncommercial use only). See [LICENSE](./LICENSE) and [NOTICE.md](./NOTICE.md).
> - Baselines and upstream sync steps are documented in [NOTICE.md](./NOTICE.md) (an `upstream` remote is configured).
>
> The modules under `src-tauri/src/sources/` are source-by-source Rust ports of musicdl; all rights remain with the original author.

### Screenshots:

<table align="center" border="0" cellpadding="10">
  <tr>
    <td align="center">
      <img src="images/1.png" width="350"><br>
      <b>Image1</b>
    </td>
    <td align="center">
      <img src="images/2.png" width="350"><br>
      <b>Image2</b>
    </td>
    <td align="center">
      <img src="images/3.png" width="350"><br>
      <b>Image3</b>
    </td>
  </tr>
</table>

## Rust version (main)

Rewritten with **Rust + Tauri 2**: much smaller installer, no Python runtime (uses the system WebView2).

### Build

```bash
cd src-tauri
cargo build --release

# Output: src-tauri/target/release/musicdownload.exe
```

macOS builds (unsigned arm64 / x64 dmg) are produced by GitHub Actions; see [Releases](https://github.com/dgkm520/musicDownload/releases).

Bundle an installer (optional, requires Tauri CLI):

```bash
cargo install tauri-cli --version "^2"
cd src-tauri
cargo tauri build
```

### Usage

1. Pick music sources (Kuwo and Kugou are checked by default), set per-source result count and save directory;
2. Type a keyword and press Enter, or switch to "Parse playlist link" and paste a playlist URL;
3. Check songs (or use the right-click menu to select all), choose the download scope, and click "Download selected".

The source card has a "Select all" toggle; the top-right corner shows the version and an update entry
(icon only when up to date, text when a new version is found). Clicking it opens the update center with the
embedded changelog (set `HTTPS_PROXY` before launch if GitHub is slow/blocked).

The default save directory is `已下载音乐/` next to the executable (`~/Music/MusicDownload` on macOS).

### Source porting status (tested locally, Dec 2026)

| Source | Status |
|--------|--------|
| Kuwo | Working (search / download / lyrics / cover) |
| Kugou | Working for free tracks; VIP tracks need login and are dropped |
| NetEase Cloud | Working for free tracks; VIP tracks are dropped |
| Soda | Working (anonymous quality) |
| 5sing, Joox, StreetVoice, Jamendo, Apple Music | Working (StreetVoice uses direct mp3; Apple Music is 30s preview) |
| Migu | Anonymous listen-url API currently fails; requires login, returns 0 |
| Qianqian | Track-link API requires login; returns 0 anonymously |
| QQ Music | Anonymous vkey is empty (needs QIMEI/login), returns 0 |
| Spotify / Deezer / Qobuz | Anonymous preview only; implemented, but their domains are unreachable from the test network |
| SoundCloud | Needs client_id scraped from the site; soundcloud.com unreachable from the test network |
| TIDAL | Anonymous API returns 401; requires an account |

> Platform APIs change frequently; some sources may return no results. Failure reasons are shown after each search.
> Spotify / Deezer / Qobuz / SoundCloud work on networks that can reach their domains (anonymous preview level).

See [CHANGELOG.md](./CHANGELOG.md) for version history.

## Python version (legacy, archived under `python/`)

```bash
# Requires Python 3.13
python -m venv gqb313
gqb313\Script\Activate.bat
pip install -r python/requirements.txt
python python/musicdownload.py
```

Build with PyInstaller:

```bash
cd python
.\make_release.bat    # Windows
bash make_release.sh  # Linux / macOS
```
