# AGENTS.md

供 AI 代理在本仓库工作时的指引。仓库结构、构建方式、编码约定与来源许可均以此为准。

## 仓库性质

- **混合项目**：`python/` 为原 Python 实现（归档参考），`src-tauri/` 为 Rust + Tauri 2 主线，`ui/` 为内嵌静态前端。
- **多上游衍生**：克隆自 [MrsEWE44/musicDownload](https://github.com/MrsEWE44/musicDownload)，
  音源逻辑移植自 [CharlesPikachu/musicdl](https://github.com/CharlesPikachu/musicdl)。
- **许可证**：PolyForm Noncommercial License 1.0.0（仅限非商业）。移植的文件必须保留原作者署名，
  版本基线见 [NOTICE.md](./NOTICE.md)，不得移除。

## 开发流程（四阶段）

本仓库用 OpenSpec 管变更生命周期，用本文件下方各章（Rust 编码约定 / 前端约定 / 测试要求 / 发布 / 上游同步）管代码纪律。
两者不重复：约束只在对应章节说一次，OpenSpec artifacts 只引用、不复述。

- 本仓库已用 `openspec init --tools agents` 初始化：`openspec/config.yaml`、`openspec/changes/`、`openspec/specs/`
  与 `.agents/skills/`（6 个 skill）。CLI 升级后用 `openspec update` 刷新，不要重复 init。
- `agents` 目标没有命令适配器（init 会提示 `Commands skipped for: agents`），所以是 skill 形式而不是 `/opsx:*` 命令：
  `/openspec-propose`、`/openspec-apply-change`、`/openspec-archive-change`、`/openspec-explore`、
  `/openspec-update-change`、`/openspec-sync-specs`。其他工具直接调 CLI（`openspec new change <name>`、
  `openspec status --change <name>`、`openspec validate`、`openspec archive`），不要照抄 skill 名。
- Qoder Desktop 读项目级 `.agents/skills`；旧 `qodercli` 1.1.6 只发现 `.qoder/skills`，
  要在 CLI 里用这些 skill 需另建 `.qoder/skills` 的目录联接或副本。

### 阶段 1：需求探索

- 需求含糊或方案要较真时，先用 `grilling` / `domain-modeling` 把动机、边界和术语钉住。
- 探索结论若构成新的事实（音源接口行为、限流与鉴权要求、歌单解析规则），先写进
  `openspec/specs/<capability>/spec.md` 并沿用既有编号，再进提案。
- 外部音源的结论必须有 `probe` 实测输出作证据，不能只看 `python/` 里的 musicdl 实现推断；
  本机网络不可达的音源如实标注为「未验证」，不要写成已支持。
- 没有证据支撑的架构改动（换 HTTP 层、改 `Song` 契约、动 UI 嵌入方式）不开工。

### 阶段 2：规范管理（OpenSpec）

- 用 `/openspec-propose` 建变更，产物落在 `openspec/changes/<change>/`：
  `proposal.md`（为什么做）、`specs/<capability>/spec.md`（需求与场景）、`design.md`（技术取舍）、`tasks.md`（任务账本）。
  依赖顺序 proposal → specs → design → tasks，用 `openspec status --change <change>` 看进度。
- 一个 change 只对齐一个可验收目标；「音源改动 + UI 改动 + 发版」要拆开。
- 书写规范：正文中文，结构关键字与标题保持英文（`## Why`、`## ADDED Requirements`、`### Requirement:`、
  `#### Scenario:`、`MUST`）。校验器只认需求正文里的 `SHALL`/`MUST`（标题不算），中文正文必然触发
  「缺少 SHALL/MUST」「Why 不足 50 字符」两类 WARNING，属预期；`--strict` 会把 WARNING 计为失败，
  所以验收标准是「无 ERROR」，主规格用 `openspec validate --specs`（非 strict）看是否全绿。
- 纯文档/工具类变更没有规格 delta，必须在 `.openspec.yaml` 里设 `skip_specs: true`，否则 validate 报错。
- 进实现前 `openspec validate <change> --strict` 必须无 ERROR。

### 阶段 3：代码实现

- `/openspec-apply-change` 按 `tasks.md` 推进；OpenSpec 只当任务账本，不代替工程纪律。
- 改动落在正确的层：音源解析进 `src-tauri/src/sources/`，网络与探测进 `http.rs`，
  命令与前后端契约进 `commands.rs` / `song.rs`，`ui/` 只做渲染与交互。
- 写功能或修 bug 前先写测试（`util.rs`、`updater.rs` 已有 `#[cfg(test)]` 模式可参考）；
  根因不明先做系统性调试，不要靠猜测改音源解析。
- 依赖外部接口的音源逻辑用 `probe` 实测验收，不要为凑覆盖率写假测试。
- 音源与署名相关的硬约束见「Rust 编码约定」「上游同步」，此处不复述。
- 声称完成前本地验证，并把验证结果写进 `tasks.md`。

### 阶段 4：验证

验证手段按被改的东西选，不要用错：

- 纯逻辑（`util.rs` / `updater.rs` 等）：`cd src-tauri && cargo test`。
- 后端与音源：`cargo build` 零错误，再用 `cargo run --bin probe -- <SourceClient> <关键词> <数量> [download|playlist]` 真实跑一次。
- 前端：改 `ui/` 后重新编译 release，再用 WebView2 CDP 端到端操作界面（命令见「测试要求」）。
- 发布脚本：先 `python scripts/release.py --dry-run` 核对动作与资产命名；真正发布只在用户明确指令时执行（见「发布」）。
- macOS 产物：本机无法验证，只能靠 `release-macos` workflow；涉及 macOS 专属配置的改动要在 `tasks.md` 写明「未本机验证」。
- 管道会吞掉退出码：`cargo test | tail` 会假绿，用 `set -o pipefail` 或直接看 `$?`。
- 汇报时区分夹具证据与现场证据：单元测试全绿不代表音源接口仍然可用。

验证通过后归档：

- 当天 `openspec archive <change>`（或 `/openspec-archive-change`），别让 `openspec/changes/` 堆着；归档会把变更移到
  `openspec/changes/archive/<日期>-<change>/` 并更新 `openspec/specs/`，需连同归档目录一起提交。
- 归档前后各跑一次 `openspec validate <change> --strict`。
- `## MODIFIED Requirements` 是整块替换：少写一个现有场景，validate 报 ERROR、archive 直接中止且不改任何文件；
  只改正文、保留原场景名。需要保留主规格现状时用 `--skip-specs`（跳过主规格更新）。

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

发布脚本：`scripts/release.py`（仅用 Python 标准库），把整套发版流程固化在仓库内：
上传 Windows 包 → 触发 macOS Actions 构建并等待 → 校验资产 → 统一回填三平台下载说明。

前置：

1. 更新 [CHANGELOG.md](./CHANGELOG.md)：把「待发布」整理为 `## [x.y.z] - YYYY-MM-DD`，并新开空「待发布」。
2. 同步版本号：`src-tauri/Cargo.toml` 与 `src-tauri/tauri.conf.json` 的 `version` 保持一致。
3. 构建：`cd src-tauri && cargo build --release`（产物默认上传 `target/release/musicdownload.exe`）。

```bash
# 完整发版：Windows 上传 + 触发 macOS 构建 + 等待 + 回填三平台说明
python scripts/release.py --macos --force --proxy http://127.0.0.1:10808

# 其他常用
python scripts/release.py                          # 只上传 Windows 资产
python scripts/release.py --body-only --proxy ...  # 仅按现有资产重建 Release 说明
python scripts/release.py --dry-run                # 只打印将要执行的动作
python scripts/release.py --tag v1.0.1 --notes-file notes.md --asset path/to/app.exe
python scripts/release.py --macos --ref master --timeout-min 60 --workflow release-macos.yml
```

- **Token**：优先读 `GITHUB_TOKEN` / `GH_TOKEN`；没有则用 `git credential fill`
  （Windows 下即 Git Credential Manager 中保存的 github.com 凭据）。脚本不会把 token 写入文件或日志。
- **资产命名**：`MusicDownload-<tag>-windows-x64.exe`、`-macos-arm64.dmg`、`-macos-x64.dmg`；脚本会为每个资产上传 `.sha256` 并校验大小。
- **说明来源**：默认自动截取 `CHANGELOG.md` 中对应版本的章节；`--macos` 完成后会按实际资产重建三平台下载表与哈希（`--body-only` 可单独刷新）。
- **macOS 构建**：`--macos` 通过 workflow_dispatch 触发 `.github/workflows/release-macos.yml`，轮询到结束并校验 dmg 资产存在；失败会直接报出 Actions 链接。
- **代理**：脚本不内置代理；直连不通时用 `--proxy`，或设置 `HTTPS_PROXY` 环境变量。
- 发布成功后可 `git fetch --tags` 同步远端 tag。
- 发布属于外部可见操作，**只在用户明确下达发布指令时执行**。

### macOS 构建（GitHub Actions）

Windows 本机无法产出 `.app/.dmg`，使用 [.github/workflows/release-macos.yml](./.github/workflows/release-macos.yml)：

- 运行环境 `macos-latest`（`macos-14` 镜像已不受 GitHub Actions 支持），矩阵构建
  `aarch64-apple-darwin` 与 `x86_64-apple-darwin` 两个 dmg（未签名）。
- 触发：推荐 `python scripts/release.py --macos ...`（自动 dispatch + 等待 + 回填说明）；
  也可在 Actions 页面手动运行 `release-macos` 并填入已存在的 Release tag。
  工作流会把 `MusicDownload-<tag>-macos-arm64.dmg` / `-x64.dmg` 及 `.sha256` 上传到该 Release（`--clobber`）。
- macOS 专属配置在 `src-tauri/tauri.macos.conf.json`（`targets: ["app","dmg"]` + `icon.icns`）。
- macOS 保存目录为 `~/Music/MusicDownload`（`.app` 包内不可写）；`reveal` 使用 `open` 命令。
- 未签名包首次打开：右键 → 打开，或 `xattr -dr com.apple.quarantine /Applications/MusicDownload.app`。

## 在线更新（应用内）

- 版本号：`updater::app_version` 读取 `Cargo.toml` 的 version，界面顶部显示 `vX.Y.Z`。
- 入口：顶部右侧固定入口。已是最新时只显示小图标；有新版本时变为「发现新版本 vX.Y.Z」文字按钮，点击打开「更新中心」。
- 更新日志：来自编译时内置的 `CHANGELOG.md`（`include_str!("../../CHANGELOG.md")`），前端按 Markdown 渲染；
  **发布新版本前必须先更新 CHANGELOG**，否则更新中心看不到该版本的说明。
- 检查更新：`check_update` 先请求 GitHub API `/releases/latest`；未登录请求可能被 IP 限流（403），
  会自动回退到网页 `https://github.com/dgkm520/musicDownload/releases/latest` 的跳转解析 tag，无需 token。
- 资产匹配依赖命名约定，发布时必须保持：
  `MusicDownload-<tag>-windows-x64.exe`、`MusicDownload-<tag>-macos-arm64.dmg`、`MusicDownload-<tag>-macos-x64.dmg`
  （`scripts/release.py` 与 macOS workflow 已按此命名）。
- 下载：`download_update` 保存到 `%LOCALAPPDATA%\MusicDownload\updates`（macOS 为 `~/Downloads`）；
  若存在 `<资产名>.sha256` 会自动校验，`release.py` 现在会同时上传该文件。
- 安装：Windows 生成临时 `.cmd`，等当前进程退出后覆盖 exe 并重启；macOS 打开 dmg，由用户拖入「应用程序」。
- 网络：reqwest 默认走系统代理；国内环境可设置 `HTTPS_PROXY`（例如 `http://127.0.0.1:10808`）后再启动应用。

## Git 与提交

- `origin` = `https://github.com/dgkm520/musicDownload.git`，`upstream` = 原项目。
- **没有明确指令不要 commit/push**；提交用约定式前缀 + 中文正文列要点，署名要求见本机的
  `AGENTS.local.md`（不入库）。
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
