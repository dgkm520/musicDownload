# AGENTS.md

供 AI 代理在本仓库工作时的指引。仓库结构、构建方式、编码约定与来源许可均以此为准。

## 仓库性质

- **混合项目**：`python/` 为原 Python 实现（归档参考），`src-tauri/` 为 Rust + Tauri 2 主线，`ui/` 为内嵌静态前端。
- **多上游衍生**：克隆自 [MrsEWE44/musicDownload](https://github.com/MrsEWE44/musicDownload)，
  音源逻辑移植自 [CharlesPikachu/musicdl](https://github.com/CharlesPikachu/musicdl)。
- **许可证**：PolyForm Noncommercial License 1.0.0（仅限非商业）。移植的文件必须保留原作者署名，
  版本基线见 [NOTICE.md](./NOTICE.md)，不得移除。

## 目录结构

```
python/                 原 Python 版（musicdownload.py 等，三份脚本内容相同）
src-tauri/              Rust 后端（Tauri 2）
  src/main.rs           入口（windows_subsystem = "windows"）
  src/lib.rs            Tauri Builder、命令注册
  src/commands.rs       search / download / default_dir / pick_dir / reveal
  src/song.rs           Song 数据模型（camelCase 序列化给前端）
  src/http.rs           共享 reqwest 客户端、音频地址探测 probe、Qs 查询串
  src/util.rs           文件名清理、时长格式化、HTML 实体解码等
  src/sources/mod.rs    音源注册表（ALL_SOURCES）与 search/parse_playlist 分派
  src/sources/*.rs      17 个音源，每个文件对应 musicdl 的一个同名声源
  src/bin/probe.rs      命令行搜索/下载探针
  logs/                 本地构建日志（已 gitignore）
ui/                     静态前端（index.html / app.js / style.css），编译时嵌入
```

## 常用命令

```bash
# 开发构建（MSVC 工具链）
cd src-tauri && cargo build

# 发布构建（opt-level=z + LTO，产物约 6MB）
cd src-tauri && cargo build --release
# 或仓库根目录：build.bat / bash build.sh

# 运行
src-tauri/target/release/musicdownload.exe

# 命令行验证某个音源（第 4 个参数传 download 会真实落盘）
cd src-tauri
cargo run --bin probe -- KuwoMusicClient "周杰伦" 3
cargo run --bin probe -- JamendoMusicClient "love" 2 download
cargo run --bin probe -- NeteaseMusicClient <歌单链接> 2 playlist
```

- UI 是 `frontendDist: "../ui"`，**改动 `ui/` 后必须重新编译**才会生效。
- 本机默认工具链是 `stable-x86_64-pc-windows-msvc`；**不要添加 `rust-toolchain.toml`**，
  否则会落到 gnu host 并因缺 dlltool 编译失败。

## Rust 编码约定

- 音源模块必须导出：

```rust
pub async fn search(ctx: &Ctx, keyword: &str) -> anyhow::Result<Vec<Song>>
pub async fn parse_playlist(ctx: &Ctx, url: &str) -> anyhow::Result<Vec<Song>> // 不支持则省略
```

- **只返回可下载的歌曲**：搜索阶段解析真实地址并用 `crate::http::probe` 校验，
  `probe.ok && probe.ext` 非空才保留，否则丢弃该首（与 musicdl 的 `with_valid_download_url` 一致）。
- 每个源最多返回 `ctx.limit` 首；请求 pageSize 用 `ctx.limit.clamp(1, 100)`。
- 网络请求统一走 `crate::http`（`get/get_text/get_json/post_form/post_json`），不要自行 new reqwest Client。
- 解析外部数据禁止 `unwrap()/expect()`；静态正则初始化除外。
- **异步 Send 约束**：`url::form_urlencoded::Serializer` 不是 `Send`，在 `async` 中跨 `await` 会编译失败。
  统一用 `crate::http::Qs` 构造查询串（等价 API：`new/append_pair/finish`）。
- 新增依赖需同时更新 `src-tauri/Cargo.toml`，并在回复中说明原因。

## 前端约定

- 纯静态 HTML/JS/CSS，无 npm 构建；通过 `window.__TAURI__.core.invoke` / `.event.listen` 调用后端。
- **顶层变量名不要用 `tauri`、`invoke`、`listen`、`isTauri`**：Tauri 注入的全局会造成
  `Identifier 'isTauri' has already been declared`。当前使用 `tauriApi / tauriInvoke / tauriListen / appIsTauri`。
- CSP 在 `tauri.conf.json` 中配置；封面图走 `img-src http: https:`，IPC 需 `connect-src ipc: http://ipc.localhost`。
- 保存文件名规则：`歌名-歌手[-专辑][-歌曲ID].扩展名`，同名覆盖；有歌词时在同目录写同名 `.lrc`。

## 音源状态（2026-12-09 实测）

| 状态 | 音源 |
|------|------|
| 可用 | 酷我、酷狗（免费曲）、网易云（免费曲）、汽水、5sing、Joox、StreetVoice、Jamendo、苹果音乐（30 秒 preview） |
| 需登录/鉴权，返回空 | 咪咕、千千、QQ 音乐 |
| 本机网络不可达（代码已实现） | Spotify、Deezer、Qobuz、SoundCloud；TIDAL 匿名 401 |

调试单个音源优先用 `probe`，不要先起 UI。酷我 H5 详情接口会随机限流，代码已做重试 + 加密歌词兜底。

## 上游同步

- 基线版本、提交号与 Python→Rust 文件映射见 [NOTICE.md](./NOTICE.md)。
- 已配置 `upstream` 远端（MrsEWE44）。同步流程：`git fetch upstream` → 看 diff → 按映射改 Rust → 更新 NOTICE 基线表。
- 新增/修改音源文件时，文件头必须保留「移植自 musicdl xxx.py，原作者 CharlesPikachu，PolyForm Noncommercial 1.0.0」注释。

## 发布（GitHub Release）

发布脚本：`scripts/release.py`（仅用 Python 标准库），用于创建 Release 并上传 Windows exe。

前置：

1. 更新 [CHANGELOG.md](./CHANGELOG.md)：把「待发布」整理为 `## [x.y.z] - YYYY-MM-DD`，并新开空「待发布」。
2. 同步版本号：`src-tauri/Cargo.toml` 与 `src-tauri/tauri.conf.json` 的 `version` 保持一致。
3. 构建：`cd src-tauri && cargo build --release`（产物默认上传 `target/release/musicdownload.exe`）。

```bash
python scripts/release.py                          # tag 默认 v<Cargo.toml 版本>
python scripts/release.py --dry-run                # 只打印将要执行的动作
python scripts/release.py --proxy http://127.0.0.1:10808   # GitHub 直连不通时走本机代理
python scripts/release.py --force                  # Release 已存在时替换同名资产
python scripts/release.py --tag v1.0.1 --notes-file notes.md --asset path/to/app.exe
```

- **Token**：优先读 `GITHUB_TOKEN` / `GH_TOKEN`；没有则用 `git credential fill`
  （Windows 下即 Git Credential Manager 中保存的 github.com 凭据）。脚本不会把 token 写入文件或日志。
- **资产命名**：默认 `MusicDownload-<tag>-windows-x64.exe`；脚本会把文件大小与 SHA256 写入 Release 说明并校验上传大小。
- **说明来源**：默认自动截取 `CHANGELOG.md` 中对应版本的章节作为 Release notes。
- **代理**：脚本不内置代理；直连不通时用 `--proxy`，或设置 `HTTPS_PROXY` 环境变量。
- 发布成功后可 `git fetch --tags` 同步远端 tag。
- 发布属于外部可见操作，**只在用户明确下达发布指令时执行**。

### macOS 构建（GitHub Actions）

Windows 本机无法产出 `.app/.dmg`，使用 [.github/workflows/release-macos.yml](./.github/workflows/release-macos.yml)：

- 运行环境 `macos-14`，矩阵构建 `aarch64-apple-darwin` 与 `x86_64-apple-darwin` 两个 dmg（未签名）。
- 触发：Actions → `release-macos` → Run workflow，填入已存在的 Release tag（如 `v1.0.0`）；
  脚本会把 `MusicDownload-<tag>-macos-arm64.dmg` / `-x64.dmg` 及 `.sha256` 上传到该 Release（`--clobber` 覆盖同名资产）。
- macOS 专属配置在 `src-tauri/tauri.macos.conf.json`（`targets: ["app","dmg"]` + `icon.icns`）。
- macOS 保存目录为 `~/Music/MusicDownload`（`.app` 包内不可写）；`reveal` 使用 `open` 命令。
- 未签名包首次打开：右键 → 打开，或 `xattr -dr com.apple.quarantine /Applications/MusicDownload.app`。

## Git 与提交

- `origin` = `https://github.com/dgkm520/musicDownload.git`，`upstream` = 原项目。
- **没有明确指令不要 commit/push**；提交遵循用户的约定式提交格式与署名要求。
- 不要提交 `src-tauri/target/`、`src-tauri/logs/`、`python/build|dist/`。

## 测试要求

- 改动后端后：`cargo build` 必须零错误；涉及音源逻辑时用 `probe` 跑一次真实搜索。
- 改动 UI 后：重新编译 release，可用 WebView2 CDP 做端到端验证：

```bash
cd src-tauri/target/release
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333" ./musicdownload.exe
# 然后用 Playwright connectOverCDP('http://127.0.0.1:9333') 操作界面
```

## Python 版（归档）

```bash
cd python
pip install -r requirements.txt
python musicdownload.py      # 依赖 musicdl v2.14.2 基线，详见 NOTICE.md
```
