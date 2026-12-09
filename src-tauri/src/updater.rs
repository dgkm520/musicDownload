use crate::http;
use crate::util::sanitize_filename;
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

const REPO: &str = "dgkm520/musicDownload";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    pub notes: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub html_url: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    downloaded: u64,
    total: u64,
    percent: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEntry {
    pub tag: String,
    pub name: String,
    pub published_at: String,
    pub notes: String,
    pub html_url: String,
    pub is_latest: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseList {
    pub entries: Vec<ReleaseEntry>,
    pub has_more: bool,
    pub source: String,
}

/// 打开外部链接（仅允许 https）。
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("仅支持 https 链接".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = url;
        return Err("当前平台暂不支持打开链接".to_string());
    }
    Ok(())
}

/// 去掉 Release 说明开头的“下载”表格，只保留版本变更内容。
fn trim_release_notes(text: &str) -> String {
    let ver_re = Regex::new(r"^v?\d+\.\d+\.\d+").expect("version regex");
    let lines: Vec<&str> = text.lines().collect();
    if let Some(idx) = lines
        .iter()
        .position(|l| ver_re.is_match(l.trim_start_matches('#').trim()))
    {
        return lines[idx..].join("\n").trim().to_string();
    }
    text.trim().to_string()
}

const CHANGELOG: &str = include_str!("../../CHANGELOG.md");

/// 版本日志来自编译时内置的 CHANGELOG.md（无网络依赖，保留 Markdown 结构）。
#[tauri::command]
pub fn list_releases(page: usize) -> Result<ReleaseList, String> {
    list_releases_from_changelog(page).map_err(|e| format!("{:#}", e))
}

fn list_releases_from_changelog(page: usize) -> Result<ReleaseList> {
    let heading_re = Regex::new(r"(?m)^## \[([^\]]+)\]\s*-\s*([^\n]+)\s*$")?;
    let mut items: Vec<(usize, usize, String, String)> = Vec::new();
    for caps in heading_re.captures_iter(CHANGELOG) {
        if let Some(m) = caps.get(0) {
            items.push((
                m.start(),
                m.end(),
                caps[1].trim().to_string(),
                caps[2].trim().to_string(),
            ));
        }
    }

    let per_page = 10usize;
    let page = page.max(1);
    let start = (page - 1) * per_page;
    let total = items.len();

    let mut entries = Vec::new();
    for (idx, (_, heading_end, version, date)) in items.iter().enumerate() {
        if idx < start || entries.len() >= per_page {
            continue;
        }
        let body_end = items
            .get(idx + 1)
            .map(|(next_start, _, _, _)| *next_start)
            .unwrap_or(CHANGELOG.len());
        let notes = CHANGELOG[*heading_end..body_end].trim();
        entries.push(ReleaseEntry {
            tag: format!("v{}", version),
            name: format!("v{}", version),
            published_at: date.clone(),
            notes: notes.to_string(),
            html_url: format!("https://github.com/{}/releases/tag/v{}", REPO, version),
            is_latest: idx == 0,
        });
    }

    Ok(ReleaseList {
        entries,
        has_more: total > start + per_page,
        source: "changelog".to_string(),
    })
}

#[tauri::command]
pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// 解析 major.minor.patch，忽略前缀 v 和预发布后缀。
fn version_tuple(version: &str) -> (u64, u64, u64) {
    let core = version.trim().trim_start_matches(['v', 'V']);
    let mut parts = core
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse::<u64>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn asset_suffixes() -> Vec<&'static str> {
    if cfg!(target_os = "windows") {
        vec!["-windows-x64.exe"]
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            vec!["-macos-arm64.dmg", "-macos-universal.dmg"]
        } else {
            vec!["-macos-x64.dmg", "-macos-universal.dmg"]
        }
    } else {
        Vec::new()
    }
}

fn download_dir() -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        if let Some(base) = std::env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(base).join("MusicDownload").join("updates"));
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("无法确定下载目录"))?;
    Ok(home.join("Downloads"))
}

#[tauri::command]
pub async fn check_update() -> Result<UpdateInfo, String> {
    check_update_inner().await.map_err(|e| format!("{:#}", e))
}

async fn check_update_inner() -> Result<UpdateInfo> {
    match check_via_api().await {
        Ok(info) => Ok(info),
        Err(api_err) => check_via_html()
            .await
            .with_context(|| format!("GitHub API 检查失败（{}），HTML 备用检查也失败", api_err)),
    }
}

/// 无 token 的 API 请求会受 IP 限流（403），此时改走网页跳转。
async fn check_via_html() -> Result<UpdateInfo> {
    let headers = http::headers(&[("User-Agent", http::UA)]);
    let resp = http::get(
        "https://github.com/dgkm520/musicDownload/releases/latest",
        &headers,
    )
    .await?;
    let final_url = resp.url().to_string();
    let tag = final_url
        .split("/releases/tag/")
        .nth(1)
        .map(|s| s.split(['?', '#']).next().unwrap_or("").to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("未找到最新 Release（{}）", final_url))?;

    let html_url = format!("https://github.com/dgkm520/musicDownload/releases/tag/{}", tag);
    let base = format!(
        "https://github.com/dgkm520/musicDownload/releases/download/{}",
        tag
    );

    let mut asset_name = None;
    let mut asset_url = None;
    let mut asset_size = 0u64;
    for suffix in asset_suffixes() {
        let name = format!("MusicDownload-{}{}", tag, suffix);
        let url = format!("{}/{}", base, name);
        if let Some(size) = head_size(&url).await {
            asset_name = Some(name);
            asset_url = Some(url);
            asset_size = size;
            break;
        }
    }

    let current = env!("CARGO_PKG_VERSION").to_string();
    Ok(UpdateInfo {
        has_update: version_tuple(&tag) > version_tuple(&current),
        latest: tag,
        current,
        notes: format!("本次更新详情：{}", html_url),
        asset_name,
        asset_url,
        asset_size,
        html_url,
    })
}

async fn head_size(url: &str) -> Option<u64> {
    let resp = http::CLIENT
        .head(url)
        .header("User-Agent", http::UA)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    Some(resp.content_length().unwrap_or(0))
}

async fn check_via_api() -> Result<UpdateInfo> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", REPO);
    let headers = http::headers(&[
        ("User-Agent", http::UA),
        ("Accept", "application/vnd.github+json"),
    ]);
    let resp = http::get_json(&url, &headers)
        .await
        .context("访问 GitHub Releases 失败（国内网络可能需要设置 HTTPS_PROXY 代理）")?;

    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = resp
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if latest.is_empty() {
        bail!("GitHub 返回的版本信息为空");
    }
    let notes = trim_release_notes(
        resp.get("body").and_then(|v| v.as_str()).unwrap_or(""),
    );
    let html_url = resp
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let suffixes = asset_suffixes();
    let assets = resp
        .get("assets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut asset_name = None;
    let mut asset_url = None;
    let mut asset_size = 0u64;
    for asset in &assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if suffixes.iter().any(|suffix| name.ends_with(suffix)) {
            asset_name = Some(name.to_string());
            asset_url = asset
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            asset_size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            break;
        }
    }

    let has_update = version_tuple(&latest) > version_tuple(&current);
    Ok(UpdateInfo {
        current,
        latest,
        has_update,
        notes,
        asset_name,
        asset_url,
        asset_size,
        html_url,
    })
}

#[tauri::command]
pub async fn download_update(app: AppHandle, url: String, name: String) -> Result<String, String> {
    download_inner(app, url, name)
        .await
        .map_err(|e| format!("{:#}", e))
}

async fn fetch_expected_sha256(url: &str) -> Option<String> {
    let headers = http::headers(&[("User-Agent", http::UA)]);
    let text = http::get_text(&format!("{}.sha256", url), &headers).await.ok()?;
    text.split_whitespace().next().map(|s| s.to_string())
}

async fn download_inner(app: AppHandle, url: String, name: String) -> Result<String> {
    if !url.starts_with("https://") {
        bail!("更新地址必须是 HTTPS");
    }
    let dir = download_dir()?;
    tokio::fs::create_dir_all(&dir).await?;
    let file_path = dir.join(sanitize_filename(&name));

    let req = http::DOWNLOAD_CLIENT
        .get(&url)
        .header("User-Agent", http::UA)
        .header("Accept", "application/octet-stream");
    let resp = req.send().await?;
    if !resp.status().is_success() {
        bail!("下载失败：HTTP {}", resp.status().as_u16());
    }
    let total = resp.content_length().unwrap_or(0);

    let mut file = tokio::fs::File::create(&file_path).await?;

    use tokio::io::AsyncWriteExt;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        downloaded += chunk.len() as u64;
        file.write_all(&chunk).await?;
        if downloaded - last_emit > 256 * 1024 || downloaded == total {
            last_emit = downloaded;
            let _ = app.emit(
                "update-progress",
                UpdateProgress {
                    downloaded,
                    total,
                    percent: if total > 0 {
                        downloaded as f64 / total as f64 * 100.0
                    } else {
                        0.0
                    },
                },
            );
        }
    }
    file.flush().await?;
    drop(file);

    if downloaded < 10 * 1024 {
        let _ = tokio::fs::remove_file(&file_path).await;
        bail!("下载内容过小，疑似无效地址");
    }

    if let Some(expected) = fetch_expected_sha256(&url).await {
        let bytes = tokio::fs::read(&file_path).await?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let actual = hex::encode(hasher.finalize());
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = tokio::fs::remove_file(&file_path).await;
            bail!("SHA256 校验失败（期望 {}，实际 {}）", expected, actual);
        }
    }

    Ok(file_path.to_string_lossy().to_string())
}

#[tauri::command]
pub fn install_update(app: AppHandle, path: String) -> Result<String, String> {
    install_inner(&app, &path).map_err(|e| format!("{:#}", e))
}

fn install_inner(app: &AppHandle, path: &str) -> Result<String> {
    let new_path = PathBuf::from(path);
    if !new_path.exists() {
        bail!("安装包不存在：{}", path);
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let current = std::env::current_exe().context("无法定位当前程序")?;
        let pid = std::process::id();
        let script = std::env::temp_dir().join("musicdownload_update.cmd");
        let content = format!(
            "@echo off\r\nsetlocal\r\n:wait\r\ntasklist /FI \"PID eq {pid}\" | find \"{pid}\" >nul\r\nif not errorlevel 1 (\r\n  timeout /t 1 /nobreak >nul\r\n  goto wait\r\n)\r\ncopy /Y \"{new}\" \"{exe}\" >nul\r\nstart \"\" \"{exe}\"\r\ndel \"%~f0\"\r\n",
            pid = pid,
            new = new_path.display(),
            exe = current.display()
        );
        std::fs::write(&script, content)?;
        std::process::Command::new("cmd")
            .arg("/C")
            .arg(&script)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("启动更新脚本失败")?;

        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            handle.exit(0);
        });
        return Ok("restarting".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&new_path)
            .spawn()
            .context("打开 dmg 失败")?;
        return Ok("opened-dmg".to_string());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (app, new_path);
        bail!("当前平台暂不支持自动更新")
    }
}

#[cfg(test)]
mod tests {
    use super::version_tuple;

    #[test]
    fn compare_versions() {
        assert!(version_tuple("v1.0.1") > version_tuple("1.0.0"));
        assert!(version_tuple("v1.10.0") > version_tuple("1.9.9"));
        assert_eq!(version_tuple("1.0.0"), version_tuple("v1.0.0"));
        assert!(version_tuple("2.0") > version_tuple("1.99.99"));
    }
}
