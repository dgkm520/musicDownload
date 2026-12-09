# 更新日志

本项目的所有重要变更记录在此文件。
格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循语义化版本。

## 待发布

### 新增

- 新增 `scripts/release.py`：一键创建 GitHub Release 并上传 exe（token 取自 `GITHUB_TOKEN` 或 git 凭据，
  自动读取版本/CHANGELOG、支持 `--proxy` / `--dry-run` / `--force`）。
- 新增 `.github/workflows/release-macos.yml`：在 macOS Runner 构建 arm64 / x64 两个未签名 dmg 并附加到指定 Release。
- macOS 适配：新增 `tauri.macos.conf.json` 与 `icon.icns`；保存目录改为 `~/Music/MusicDownload`；打开目录改用 `open`。
- 界面：音乐源区域新增「全选 / 取消全选」按钮；底部显示版本号。
- 新增应用内在线更新：顶部入口（已最新仅显示小图标，有新版显示文字），更新中心读取内置 `CHANGELOG.md`
  并按 Markdown 渲染更新日志；检查 GitHub 最新 Release（API 受限时自动回退网页），按平台下载并校验
  `.sha256`；Windows 自替换重启，macOS 打开 dmg 引导覆盖。
- 发布脚本 `release.py` 同步上传 `<资产>.sha256`，供更新器校验。

## [1.0.0] - 2026-12-09

首个 Rust 版本，对应上游基线：MusicDownload `master@4e46b11`、musicdl `v2.14.2@e204b2e`（见 NOTICE.md）。

### 新增

- **Rust + Tauri 2 重写**（`src-tauri/` + `ui/`），发布产物约 6 MB，无需 Python 运行时。
- 移植 **17 个音源**：酷我、酷狗、咪咕、网易云、QQ 音乐、千千、汽水、5sing、Jamendo、Joox、
  StreetVoice、SoundCloud、Deezer、苹果音乐、Qobuz、Spotify、TIDAL。
- 前端功能对齐原版：音源多选、单源数量、保存目录、搜索后自动下载、歌单解析、
  表格排序、右键菜单、下载范围（勾选/全选/未勾选）、进度弹窗。
- 下载落盘：`歌名-歌手[-专辑][-歌曲ID].扩展名`，同时保存同名 `.lrc` 歌词。
- 命令行探针 `src/bin/probe.rs`，可独立验证任一音源的搜索/歌单/下载。
- 构建脚本 `build.bat` / `build.sh`。
- `LICENSE`（PolyForm Noncommercial 1.0.0）、`NOTICE.md`（署名、版本基线、上游同步方法）。
- `AGENTS.md`：仓库结构、编码约定、音源状态与验证流程。

### 变更

- 仓库 origin 切换为 `https://github.com/dgkm520/musicDownload.git`，并新增 `upstream` 指向原项目。
- Python 实现归档到 `python/`（三个 `musicdownload*.py` 内容相同），`requirements.txt` 增加对照版本注释。
- `README.md` / `README_EN.md` 补充来源署名、Rust 构建方式与逐源可用性状态。
- 酷我音源增加 H5 详情重试与加密歌词兜底，降低接口限流导致的歌词/封面缺失。

### 移除

- 根目录的 Python 脚本与 PyInstaller 打包脚本（已移至 `python/`）。

### 已知限制

- 咪咕、千千、QQ 音乐当前匿名接口需要登录态，结果为 0。
- Spotify / Deezer / Qobuz / SoundCloud 仅匿名 preview；部分域名在特定网络下不可达。
- 苹果音乐、Deezer、Spotify 等为 30 秒 preview；完整音质需要账号/DRM，Rust 版不提供。
- TIDAL 匿名接口返回 401，需账号。
