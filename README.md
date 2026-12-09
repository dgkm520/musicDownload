<h1 align="center">MusicDownload</h1>

<p align="center">
  🇺🇸 <a href="./README_EN.md">English</a> | 🇨🇳 <a href="./README.md">简体中文</a>
</p>

<p align="center">
 <a href="https://github.com/dgkm520/musicDownload/releases"><img alt="GitHub Release" src="https://img.shields.io/github/v/release/dgkm520/musicDownload"></a>
 <a><img alt="GitHub Repo stars" src="https://img.shields.io/github/stars/dgkm520/musicDownload?style=flat"></a>
 <a><img alt="GitHub forks" src="https://img.shields.io/github/forks/dgkm520/musicDownload?style=flat"></a>
</p>

宇宙超级无敌音乐下载器，支持无损音乐文件下载、批量下载、一键下载，支持歌单下载。

支持酷狗、酷我、QQ音乐、网易云、咪咕等主流音乐平台音乐搜索、下载。支持无损音乐文件下载。

## 来源与署名（重要）

> 本仓库是对 **[MrsEWE44/musicDownload](https://github.com/MrsEWE44/musicDownload)** 的克隆与 **Rust 重写**。
> 原项目基于 **[musicdl](https://github.com/CharlesPikachu/musicdl)**（作者 **Zhenchao Jin / CharlesPikachu**，微信公众号「Charles的皮卡丘」）
> 的示例 `musicdlgui.py` 修改而来。
>
> - 原项目作者：**MrsEWE44** — https://github.com/MrsEWE44/musicDownload
>   - 移植基线：`master @ 4e46b11c0eec5b8f2d5947da07af0d7997005c2d`（2026-05-18）
> - 上游接口库作者：**CharlesPikachu** — https://github.com/CharlesPikachu/musicdl
>   - 移植基线：**musicdl v2.14.2**，`@ e204b2e2c3592d577b8e8443a407a2819dc07882`（2026-11-20）
> - 许可证：**PolyForm Noncommercial License 1.0.0**（仅限非商业用途），详见 [LICENSE](./LICENSE) 与 [NOTICE.md](./NOTICE.md)
> - 上游版本基线与同步方法见 [NOTICE.md](./NOTICE.md)（已配置 `upstream` 远端，可直接 `git fetch upstream`）
>
> Rust 版 `src-tauri/src/sources/` 下的各音源模块按 musicdl 对应源文件逐源移植，版权与许可归原作者所有。

### 软件截图

<table align="center" border="0" cellpadding="10">
  <tr>
    <td align="center">
      <img src="images/1.png" width="350"><br>
      <b>图片1</b>
    </td>
    <td align="center">
      <img src="images/2.png" width="350"><br>
      <b>图片2</b>
    </td>
    <td align="center">
      <img src="images/3.png" width="350"><br>
      <b>图片3</b>
    </td>
  </tr>
</table>

## Rust 版（当前主线）

用 **Rust + Tauri 2** 重写，安装包更小、无需 Python 运行时（依赖系统自带的 WebView2）。

### 编译

```bash
# 需要 Rust (MSVC 工具链) 与 WebView2（Win10/11 一般自带）
cd src-tauri
cargo build --release

# 产物：src-tauri/target/release/musicdownload.exe（实测约 6 MB）
```

macOS 版（arm64 / x64 未签名 dmg）由 GitHub Actions 构建，见 [Releases](https://github.com/dgkm520/musicDownload/releases)。

打包安装程序（可选，需要 Tauri CLI）：

```bash
cargo install tauri-cli --version "^2"
cd src-tauri
cargo tauri build
```

### 使用

1. 勾选音乐源（默认酷我、酷狗），设置单源获取数量与保存目录；
2. 输入关键词回车，或选择「解析歌单链接」后粘贴歌单地址；
3. 勾选需要的歌曲（或右键菜单全选/取消），选择下载范围后点击「下载选中内容」。

应用顶部支持「全选 / 取消全选」音乐源；右上角显示版本号与更新入口（已最新只显示小图标，有新版本显示文字），
点击打开「更新中心」查看内置更新日志并一键更新（国内网络可设置 `HTTPS_PROXY` 后启动）。

默认保存目录为 exe 同级的 `已下载音乐/`（macOS 为 `~/Music/MusicDownload`）。

### 音源移植状态（本机实测，2026-12）

| 音源 | 状态 |
|------|------|
| 酷我音乐 | 可用（搜索 / 下载 / 歌词 / 封面） |
| 酷狗音乐 | 可用（免费曲目；VIP 曲目需登录，会丢弃） |
| 网易云音乐 | 可用（免费曲目；VIP 曲目会丢弃） |
| 汽水音乐 | 可用（匿名音质） |
| 5sing、Joox、StreetVoice、Jamendo、苹果音乐 | 可用（StreetVoice 直链 mp3；苹果音乐为 30 秒 preview） |
| 咪咕音乐 | 当前匿名取链接口返回「请求失败」，需登录态，结果为 0 |
| 千千音乐 | 取链接口需要登录态，匿名结果为 0 |
| QQ 音乐 | 匿名 vkey 为空（需 QIMEI / 登录），结果为 0 |
| Spotify / Deezer / Qobuz | 仅匿名 preview；代码已实现，但本机网络无法访问对应域名 |
| SoundCloud | 需要从网页抓 client_id；本机网络无法访问 soundcloud.com |
| TIDAL | 匿名接口 401，需账号 |

> 各平台接口经常变动，部分源会返回空结果；失败原因会显示在搜索完成后的提示里。
> Spotify / Deezer / Qobuz / SoundCloud 在可正常访问其域名的网络环境下可工作（均为匿名 preview 级别）。

版本变更记录见 [CHANGELOG.md](./CHANGELOG.md)。

## Python 版（旧版，已归档到 `python/`）

保留作为参考实现，功能与上图一致。

```bash
# 需要用 Python3.13
python -m venv gqb313
gqb313\Script\Activate.bat
pip install -r python/requirements.txt
python python/musicdownload.py
```

打包（PyInstaller）：

```bash
cd python
# Windows
.\make_release.bat
# Linux / macOS
bash make_release.sh
```
