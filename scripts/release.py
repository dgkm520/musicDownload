#!/usr/bin/env python3
"""创建 GitHub Release 并上传 Windows 构建产物。

用法示例：
    python scripts/release.py                          # 读取 Cargo.toml 版本，自动打 vX.Y.Z
    python scripts/release.py --tag v1.0.1             # 指定 tag
    python scripts/release.py --proxy http://127.0.0.1:10808
    python scripts/release.py --force                  # release 已存在时替换同名资产
    python scripts/release.py --dry-run                # 只打印将要执行的动作

Token 来源（按优先级）：
    1. 环境变量 GITHUB_TOKEN / GH_TOKEN
    2. git credential fill（Windows 下即 Git Credential Manager 中保存的凭据）

脚本只依赖 Python 标准库；不会把 token 写入任何文件或日志。
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

REPO = "dgkm520/musicDownload"
DEFAULT_ASSET = "src-tauri/target/release/musicdownload.exe"
ASSET_NAME_TMPL = "MusicDownload-{tag}-windows-x64.exe"

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")


def repo_root() -> Path:
    return Path(__file__).resolve().parent.parent


def read_version(root: Path) -> str:
    cargo = (root / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', cargo, re.M)
    if not m:
        sys.exit("无法从 src-tauri/Cargo.toml 读取 version")
    return m.group(1)


def read_notes(root: Path, version: str) -> str:
    path = root / "CHANGELOG.md"
    if not path.exists():
        return ""
    text = path.read_text(encoding="utf-8")
    pattern = re.compile(
        r"^## \[%s\][^\n]*\n(.*?)(?=^## |\Z)" % re.escape(version), re.M | re.S
    )
    m = pattern.search(text)
    return m.group(1).strip() if m else ""


def git(*args: str) -> str:
    out = subprocess.run(
        ["git", *args], capture_output=True, text=True, cwd=str(repo_root())
    )
    if out.returncode != 0:
        sys.exit("git %s 失败: %s" % (" ".join(args), out.stderr.strip()))
    return out.stdout.strip()


def get_token() -> str:
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        return token.strip()
    try:
        out = subprocess.run(
            ["git", "credential", "fill"],
            input="protocol=https\nhost=github.com\n\n",
            capture_output=True,
            text=True,
            check=True,
            env={**os.environ, "GIT_TERMINAL_PROMPT": "0"},
        ).stdout
    except subprocess.CalledProcessError:
        sys.exit("未找到 GitHub token：请设置 GITHUB_TOKEN，或先在 Git 凭据管理器中登录 github.com")
    for line in out.splitlines():
        if line.startswith("password="):
            return line.split("=", 1)[1].strip()
    sys.exit("git credential 未返回 password（token）")


def build_opener(proxy: str):
    if proxy:
        return urllib.request.build_opener(
            urllib.request.ProxyHandler({"http": proxy, "https": proxy})
        )
    return urllib.request.build_opener()


def api(opener, token: str, url: str, method="GET", data=None, ctype="application/json"):
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", "Bearer " + token)
    req.add_header("Accept", "application/vnd.github+json")
    req.add_header("X-GitHub-Api-Version", "2022-11-28")
    req.add_header("User-Agent", "musicdownload-release")
    if data is not None:
        req.add_header("Content-Type", ctype)
    return opener.open(req, timeout=300)


def find_release(opener, token: str, tag: str):
    url = "https://api.github.com/repos/%s/releases/tags/%s" % (REPO, urllib.parse.quote(tag))
    try:
        return json.load(api(opener, token, url))
    except urllib.error.HTTPError as err:
        if err.code == 404:
            return None
        raise


def main() -> None:
    parser = argparse.ArgumentParser(description="创建 GitHub Release 并上传 exe")
    parser.add_argument("--tag", help="tag 名，默认 v<Cargo.toml version>")
    parser.add_argument("--asset", default=DEFAULT_ASSET, help="要上传的文件")
    parser.add_argument("--asset-name", help="资产文件名，默认 MusicDownload-<tag>-windows-x64.exe")
    parser.add_argument("--notes-file", help="Release 说明文件，默认取 CHANGELOG.md 对应版本小节")
    parser.add_argument("--target", help="tag 指向的提交，默认当前 HEAD")
    parser.add_argument("--proxy", help="HTTP 代理，如 http://127.0.0.1:10808（不传则用环境变量）")
    parser.add_argument("--force", action="store_true", help="release 已存在时替换同名资产")
    parser.add_argument("--dry-run", action="store_true", help="只打印动作，不调用 API")
    args = parser.parse_args()

    root = repo_root()
    version = read_version(root)
    tag = args.tag or ("v" + version)
    asset = Path(args.asset if os.path.isabs(args.asset) else root / args.asset)
    if not asset.exists():
        sys.exit("资产不存在: %s（先执行 cargo build --release）" % asset)
    asset_name = args.asset_name or ASSET_NAME_TMPL.format(tag=tag)
    target = args.target or git("rev-parse", "HEAD")

    blob = asset.read_bytes()
    sha256 = hashlib.sha256(blob).hexdigest()

    notes = ""
    if args.notes_file:
        notes = Path(args.notes_file).read_text(encoding="utf-8").strip()
    else:
        section = read_notes(root, version)
        if section:
            notes = section
    header = (
        "Windows 免安装版（单文件 exe）。依赖系统 WebView2，Win10/11 一般自带。\n\n"
        "- 文件名：%s\n- 大小：%.2f MB\n- SHA256：%s\n\n" % (asset_name, len(blob) / 1024 / 1024, sha256)
    )
    body = header + notes

    print("repo   :", REPO)
    print("tag    :", tag, "->", target)
    print("asset  :", asset_name, "(%.2f MB)" % (len(blob) / 1024 / 1024))
    print("sha256 :", sha256)

    if args.dry_run:
        print("[dry-run] 未调用 GitHub API")
        return

    token = get_token()
    opener = build_opener(args.proxy)

    release = find_release(opener, token, tag)
    if release is None:
        payload = json.dumps(
            {
                "tag_name": tag,
                "target_commitish": target,
                "name": tag,
                "body": body,
                "draft": False,
                "prerelease": False,
            },
            ensure_ascii=False,
        ).encode("utf-8")
        release = json.load(
            api(opener, token, "https://api.github.com/repos/%s/releases" % REPO, "POST", payload)
        )
        print("created:", release["html_url"])
    else:
        print("release 已存在:", release["html_url"])
        if not args.force:
            sys.exit("如需替换同名资产，请加 --force")

    if args.force:
        for existing in release.get("assets", []):
            if existing["name"] in (asset_name, asset_name + ".sha256"):
                api(
                    opener,
                    token,
                    "https://api.github.com/repos/%s/releases/assets/%d"
                    % (REPO, existing["id"]),
                    "DELETE",
                )
                print("deleted old asset:", existing["name"])

    upload = "https://uploads.github.com/repos/%s/releases/%d/assets?name=%s" % (
        REPO,
        release["id"],
        urllib.parse.quote(asset_name),
    )
    uploaded = json.load(api(opener, token, upload, "POST", blob, "application/octet-stream"))
    print("uploaded:", uploaded["name"], uploaded["size"])
    print("download:", uploaded["browser_download_url"])

    if uploaded["size"] != len(blob):
        sys.exit("校验失败：远端大小 %d != 本地 %d" % (uploaded["size"], len(blob)))

    # 同时上传 .sha256，供内置更新器做完整性校验
    sha_name = asset_name + ".sha256"
    sha_bytes = ("%s  %s\n" % (sha256, asset_name)).encode("utf-8")
    sha_upload = "https://uploads.github.com/repos/%s/releases/%d/assets?name=%s" % (
        REPO,
        release["id"],
        urllib.parse.quote(sha_name),
    )
    sha_asset = json.load(api(opener, token, sha_upload, "POST", sha_bytes, "text/plain"))
    print("uploaded:", sha_asset["name"], sha_asset["size"])
    print("OK")


if __name__ == "__main__":
    main()
