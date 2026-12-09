# NOTICE / 来源与署名

本项目是以下两个项目的移植/衍生版本，保留原作者署名与许可证条款。
**所有移植与对照均以下表的版本基线为准**。

## 版本基线（本次移植依据）

| 上游项目 | 作者 | 仓库 | 基线版本 | 基线提交 | 提交日期 |
|----------|------|------|----------|----------|----------|
| MusicDownload | MrsEWE44 | https://github.com/MrsEWE44/musicDownload | `master`（无正式版本号） | `4e46b11c0eec5b8f2d5947da07af0d7997005c2d`（"update readme file"） | 2026-05-18 |
| musicdl | Zhenchao Jin（CharlesPikachu） | https://github.com/CharlesPikachu/musicdl | **v2.14.2** | `e204b2e2c3592d577b8e8443a407a2819dc07882`（"remove third part apis from #109"） | 2026-11-20 |

- 本仓库克隆自 MusicDownload 的上述提交，随后做了 Rust 重写。
- Rust 版 `src-tauri/src/sources/*.rs` 按 musicdl v2.14.2 的对应源文件逐源移植；每个文件头部注明了来源文件。
- 迁移日期：2026-12-09。

## 同步上游更新

本仓库已配置两个远端：

```bash
git remote -v
# origin    https://github.com/dgkm520/musicDownload.git   （自己的仓库）
# upstream  https://github.com/MrsEWE44/musicDownload.git  （原项目）
```

**同步原项目的 Python 改动：**

```bash
git fetch upstream
git log --oneline 4e46b11..upstream/master   # 看原项目新增了什么
git diff 4e46b11..upstream/master -- '*.py' README.md
# 需要吸收的功能，按 Python 逻辑更新到 src-tauri/src/sources/ 与 ui/ 后提交
```

**同步 musicdl（音源接口）改动：**

```bash
git clone https://github.com/CharlesPikachu/musicdl /tmp/musicdl-ref
cd /tmp/musicdl-ref
git log --oneline e204b2e..origin/master      # 看接口新增/变更
git diff e204b2e..origin/master -- musicdl/modules/sources/
# Python 文件与 Rust 模块的对应关系：
#   kuwo.py -> sources/kuwo.rs        migu.py  -> sources/migu.rs
#   kugou.py -> sources/kugou.rs      qq.py    -> sources/qq.rs
#   netease.py -> sources/netease.rs  qianqian.py -> sources/qianqian.rs
#   soda.py -> sources/soda.rs        fivesing.py -> sources/fivesing.rs
#   jamendo.py -> sources/jamendo.rs  joox.py  -> sources/joox.rs
#   streetvoice.py -> sources/streetvoice.rs
#   soundcloud.py -> sources/soundcloud.rs
#   deezer.py -> sources/deezer.rs    apple.py -> sources/apple.rs
#   qobuz.py -> sources/qobuz.rs      spotify.py -> sources/spotify.rs
#   tidal.py -> sources/tidal.rs
```

> 同步时请先更新本表的基线提交/版本，再改代码，保证“代码与基线”始终一一对应。

## 原始项目（GUI 与功能设计）

- **MusicDownload** — 作者 **MrsEWE44**
  - 仓库：https://github.com/MrsEWE44/musicDownload
  - 本仓库克隆自该项目（版本基线见上表），并在此基础上做了 Rust 重写。

## 上游音乐接口库（Python 版的核心）

- **musicdl** — 作者 **Zhenchao Jin（CharlesPikachu）**
  - 仓库：https://github.com/CharlesPikachu/musicdl
  - 微信公众号：Charles的皮卡丘
  - 许可证：**PolyForm Noncommercial License 1.0.0**
  - `python/musicdownload.py` 基于 musicdl 的示例 `examples/musicdlgui/musicdlgui.py` 修改；
    `src-tauri/src/sources/` 下的各音源模块按 musicdl v2.14.2 对应源文件逐源移植（Rust 重写），
    版权与许可归原作者所有。

## 许可证说明

本项目整体沿用上游的 **PolyForm Noncommercial License 1.0.0**（见 [LICENSE](./LICENSE)），
仅允许非商业用途。若需商业使用，请自行联系原作者获得授权，或移除所有源自 musicdl 的实现。
