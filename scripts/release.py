#!/usr/bin/env python3
"""创建/更新 GitHub Release，上传 Windows 包，并可触发 macOS 构建。

完整发版（Windows 上传 + 触发 macOS 构建 + 回填三平台说明）：
    python scripts/release.py --macos --force --proxy http://127.0.0.1:10808

常用组合：
    python scripts/release.py                       # 只上传 Windows 资产
    python scripts/release.py --tag v1.0.1          # 指定 tag
    python scripts/release.py --body-only --proxy ...  # 仅按现有资产重建 Release 说明
    python scripts/release.py --dry-run             # 只打印动作，不调用 API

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
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

REPO = "dgkm520/musicDownload"
DEFAULT_ASSET = "src-tauri/target/release/musicdownload.exe"
ASSET_NAME_TMPL = "MusicDownload-{tag}-windows-x64.exe"
MAC_WORKFLOW = "release-macos.yml"
MAC_ASSETS = [
    ("macOS Apple Silicon (arm64)", "MusicDownload-{tag}-macos-arm64.dmg"),
    ("macOS Intel (x64)", "MusicDownload-{tag}-macos-x64.dmg"),
]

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


def fetch_text(opener, url: str) -> str:
    req = urllib.request.Request(url, headers={"User-Agent": "musicdownload-release"})
    with opener.open(req, timeout=120) as resp:
        return resp.read().decode("utf-8", "replace")


def asset_sha(opener, release, asset_name: str):
    asset = next((a for a in release.get("assets", []) if a["name"] == asset_name), None)
    if asset is None:
        return None
    # GitHub 资产自带 digest，优先使用（.sha256 文件可能被 CDN 缓存旧内容）
    digest = asset.get("digest") or ""
    if digest.startswith("sha256:"):
        return digest.split(":", 1)[1]
    sha_name = asset_name + ".sha256"
    for item in release.get("assets", []):
        if item["name"] == sha_name:
            try:
                return fetch_text(opener, item["browser_download_url"]).split()[0]
            except Exception:
                return None
    return None


def build_body(opener, release, tag: str, notes: str) -> str:
    assets = {a["name"]: a for a in release.get("assets", [])}
    rows = []
    hashes = []

    def add_row(label, name):
        asset = assets.get(name)
        if not asset:
            return False
        rows.append(
            "| %s | [%s](%s) | %.2f MB |"
            % (label, name, asset["browser_download_url"], asset["size"] / 1024 / 1024)
        )
        sha = asset_sha(opener, release, name)
        if sha:
            hashes.append("%s  %s" % (sha, name))
        return True

    add_row("Windows x64", "MusicDownload-%s-windows-x64.exe" % tag)
    mac_found = False
    for label, tmpl in MAC_ASSETS:
        if add_row(label, tmpl.format(tag=tag)):
            mac_found = True

    parts = ["## 下载", "", "| 平台 | 文件 | 大小 |", "|------|------|------|"]
    parts.extend(rows)
    parts.append("")
    if hashes:
        parts.extend(["SHA256：", "", "```text"])
        parts.extend(hashes)
        parts.extend(["```", ""])
    parts.extend(
        [
            "说明：",
            "",
            "- Windows：免安装单文件，依赖系统 WebView2（Win10/11 一般自带）。",
            "- macOS（未签名）：拖入「应用程序」后首次打开请右键 → 打开，或执行",
            "  `xattr -dr com.apple.quarantine /Applications/MusicDownload.app`；",
            "  Apple Silicon 下载 arm64，Intel Mac 下载 x64。",
        ]
    )
    if mac_found:
        parts.append("- macOS 包由 GitHub Actions（%s）构建。" % MAC_WORKFLOW)
    if notes:
        parts.extend(["", notes])
    return "\n".join(parts).strip() + "\n"


def update_body(opener, token, release, tag: str, notes: str):
    body = build_body(opener, release, tag, notes)
    payload = json.dumps({"body": body}, ensure_ascii=False).encode("utf-8")
    updated = json.load(
        api(
            opener,
            token,
            "https://api.github.com/repos/%s/releases/%d" % (REPO, release["id"]),
            "PATCH",
            payload,
        )
    )
    print("release body updated:", updated["html_url"])


def latest_dispatch_run(opener, token, workflow: str):
    url = "https://api.github.com/repos/%s/actions/workflows/%s/runs?event=workflow_dispatch&per_page=1" % (
        REPO,
        workflow,
    )
    try:
        data = json.load(api(opener, token, url))
        runs = data.get("workflow_runs") or []
        return runs[0] if runs else None
    except urllib.error.HTTPError:
        return None


def dispatch_macos(opener, token, workflow: str, tag: str, ref: str):
    payload = json.dumps({"ref": ref, "inputs": {"tag": tag}}).encode("utf-8")
    api(
        opener,
        token,
        "https://api.github.com/repos/%s/actions/workflows/%s/dispatches" % (REPO, workflow),
        "POST",
        payload,
    )


def wait_macos(opener, token, workflow: str, previous_id, timeout_min: int):
    deadline = time.time() + timeout_min * 60
    last_status = None
    while time.time() < deadline:
        url = "https://api.github.com/repos/%s/actions/workflows/%s/runs?event=workflow_dispatch&per_page=5" % (
            REPO,
            workflow,
        )
        data = json.load(api(opener, token, url))
        runs = data.get("workflow_runs") or []
        run = None
        for item in runs:
            if previous_id is None or item["id"] != previous_id:
                run = item
                break
        if run:
            status = run.get("status")
            if status != last_status:
                print("macos run:", run["id"], status, run.get("html_url", ""))
                last_status = status
            if status == "completed":
                conclusion = run.get("conclusion")
                print("macos conclusion:", conclusion)
                if conclusion != "success":
                    sys.exit("macOS 构建失败：%s" % run.get("html_url", ""))
                return run
        time.sleep(20)
    sys.exit("等待 macOS 构建超时（%d 分钟）" % timeout_min)


def verify_mac_assets(opener, token, tag: str):
    release = find_release(opener, token, tag)
    names = {a["name"] for a in release.get("assets", [])}
    missing = [tmpl.format(tag=tag) for _, tmpl in MAC_ASSETS if tmpl.format(tag=tag) not in names]
    if missing:
        sys.exit("macOS 资产缺失：%s" % ", ".join(missing))
    return release


def main() -> None:
    parser = argparse.ArgumentParser(description="创建/更新 GitHub Release（Windows + macOS）")
    parser.add_argument("--tag", help="tag 名，默认 v<Cargo.toml version>")
    parser.add_argument("--asset", default=DEFAULT_ASSET, help="要上传的 Windows 文件")
    parser.add_argument("--asset-name", help="Windows 资产名，默认 MusicDownload-<tag>-windows-x64.exe")
    parser.add_argument("--notes-file", help="Release 说明文件，默认取 CHANGELOG.md 对应版本小节")
    parser.add_argument("--target", help="tag 指向的提交，默认当前 HEAD")
    parser.add_argument("--proxy", help="HTTP 代理，如 http://127.0.0.1:10808（不传则用环境变量）")
    parser.add_argument("--force", action="store_true", help="release 已存在时替换同名资产")
    parser.add_argument("--macos", action="store_true", help="触发 macOS 构建并等待完成")
    parser.add_argument("--workflow", default=MAC_WORKFLOW, help="macOS 工作流文件名")
    parser.add_argument("--ref", default="master", help="触发工作流的分支")
    parser.add_argument("--timeout-min", type=int, default=60, help="等待 macOS 构建的分钟数")
    parser.add_argument("--body-only", action="store_true", help="只按现有资产重建 Release 说明")
    parser.add_argument("--dry-run", action="store_true", help="只打印动作，不调用 API")
    args = parser.parse_args()

    root = repo_root()
    version = read_version(root)
    tag = args.tag or ("v" + version)
    target = args.target or git("rev-parse", "HEAD")

    notes = ""
    if args.notes_file:
        notes = Path(args.notes_file).read_text(encoding="utf-8").strip()
    else:
        notes = read_notes(root, version)

    if args.body_only:
        token = get_token()
        opener = build_opener(args.proxy)
        release = find_release(opener, token, tag)
        if release is None:
            sys.exit("Release %s 不存在" % tag)
        if args.dry_run:
            print(build_body(opener, release, tag, notes))
            return
        update_body(opener, token, release, tag, notes)
        return

    asset = Path(args.asset if os.path.isabs(args.asset) else root / args.asset)
    if not asset.exists():
        sys.exit("资产不存在: %s（先执行 cargo build --release）" % asset)
    asset_name = args.asset_name or ASSET_NAME_TMPL.format(tag=tag)

    blob = asset.read_bytes()
    sha256 = hashlib.sha256(blob).hexdigest()

    print("repo   :", REPO)
    print("tag    :", tag, "->", target)
    print("asset  :", asset_name, "(%.2f MB)" % (len(blob) / 1024 / 1024))
    print("sha256 :", sha256)
    print("macos  :", "是" if args.macos else "否")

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
                "body": notes,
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

    sha_name = asset_name + ".sha256"
    sha_bytes = ("%s  %s\n" % (sha256, asset_name)).encode("utf-8")
    sha_upload = "https://uploads.github.com/repos/%s/releases/%d/assets?name=%s" % (
        REPO,
        release["id"],
        urllib.parse.quote(sha_name),
    )
    sha_asset = json.load(api(opener, token, sha_upload, "POST", sha_bytes, "text/plain"))
    print("uploaded:", sha_asset["name"], sha_asset["size"])

    if args.macos:
        previous = latest_dispatch_run(opener, token, args.workflow)
        dispatch_macos(opener, token, args.workflow, tag, args.ref)
        print("macos workflow dispatched:", args.workflow, "ref=", args.ref)
        wait_macos(opener, token, args.workflow, previous["id"] if previous else None, args.timeout_min)
        release = verify_mac_assets(opener, token, tag)
    else:
        release = find_release(opener, token, tag)

    update_body(opener, token, release, tag, notes)
    print("OK")


if __name__ == "__main__":
    main()
