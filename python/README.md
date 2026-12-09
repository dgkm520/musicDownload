# Python 版（旧版，仅供参考）

这里的文件是原项目的 Python 实现，已归档保留：

- 原作者：**MrsEWE44** — https://github.com/MrsEWE44/musicDownload
- 上游库：**musicdl**（作者 CharlesPikachu / Charles的皮卡丘）— https://github.com/CharlesPikachu/musicdl
- 许可证：**PolyForm Noncommercial License 1.0.0**（见仓库根目录 `LICENSE` 与 `NOTICE.md`）

运行：

```bash
python -m venv gqb313
gqb313\Script\Activate.bat
pip install -r requirements.txt
python musicdownload.py
```

三个 `musicdownload*.py` 文件内容相同（调试/测试副本），打包脚本为 `make_release.bat` / `make_release.sh`。

当前主线已迁移到仓库根目录的 Rust + Tauri 2 实现（`src-tauri/` + `ui/`）。
