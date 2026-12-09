use crate::http;
use crate::song::Song;
use crate::sources::{self, Ctx};
use crate::util::sanitize_filename;
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_dialog::DialogExt;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMetaOut {
    pub id: String,
    pub cn: String,
}

#[tauri::command]
pub fn list_sources() -> Vec<SourceMetaOut> {
    sources::ALL_SOURCES
        .iter()
        .map(|m| SourceMetaOut {
            id: m.id.to_string(),
            cn: m.cn.to_string(),
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchArgs {
    pub sources: Vec<String>,
    pub keyword: String,
    pub limit: usize,
    pub mode: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceResult {
    pub source: String,
    pub cn: String,
    pub songs: Vec<Song>,
    pub error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SourceResult>,
}

#[tauri::command]
pub async fn search(args: SearchArgs) -> SearchResponse {
    let keyword = args.keyword.trim().to_string();
    let limit = args.limit.max(1);
    let playlist_mode = args.mode.contains("歌单") || args.mode == "playlist";

    let futures = args.sources.into_iter().map(|id| {
        let keyword = keyword.clone();
        async move {
            let cn = sources::display_name(&id).to_string();
            let sid = id.clone();
            let fut = async move {
                let ctx = Ctx { limit };
                if playlist_mode {
                    sources::parse_playlist(&sid, &ctx, &keyword).await
                } else {
                    sources::search(&sid, &ctx, &keyword).await
                }
            };
            match tokio::time::timeout(Duration::from_secs(90), fut).await {
                Ok(Ok(songs)) => SourceResult {
                    source: id,
                    cn,
                    songs,
                    error: None,
                },
                Ok(Err(err)) => SourceResult {
                    source: id,
                    cn,
                    songs: Vec::new(),
                    error: Some(err.to_string()),
                },
                Err(_) => SourceResult {
                    source: id,
                    cn,
                    songs: Vec::new(),
                    error: Some("搜索超时（90 秒）".to_string()),
                },
            }
        }
    });

    SearchResponse {
        results: futures_util::future::join_all(futures).await,
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub done: usize,
    pub total: usize,
    pub current: String,
    pub status: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub success: usize,
    pub failed: Vec<String>,
    pub dir: String,
}

fn filename_base(song: &Song) -> String {
    let mut parts = vec![song.song_name.clone(), song.singers.clone()];
    if !song.album.trim().is_empty() {
        parts.push(song.album.clone());
    }
    if !song.identifier.trim().is_empty() {
        parts.push(song.identifier.clone());
    }
    sanitize_filename(&parts.join("-"))
}

pub async fn save_song(song: &Song, dir: &Path) -> Result<PathBuf> {
    let ext = if song.ext.trim().is_empty() { "mp3" } else { song.ext.trim() };
    let base = filename_base(song);
    let path = dir.join(format!("{}.{}", base, ext));
    if path.exists() {
        let _ = tokio::fs::remove_file(&path).await;
    }

    let mut req = http::DOWNLOAD_CLIENT.get(&song.download_url);
    for (k, v) in &song.headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {}", resp.status().as_u16()));
    }
    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    if ctype.starts_with("text/") || ctype.contains("json") || ctype.contains("xml") {
        return Err(anyhow!("返回的不是音频（{}）", ctype));
    }

    let mut file = tokio::fs::File::create(&path).await?;
    let mut written: u64 = 0;
    let mut stream = resp.bytes_stream();
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        written += chunk.len() as u64;
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);

    if written < 10 * 1024 {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(anyhow!("下载内容过小（{} 字节），疑似无效地址", written));
    }

    if let Some(lyric) = &song.lyric {
        if !lyric.trim().is_empty() {
            let lrc = dir.join(format!("{}.lrc", base));
            let _ = tokio::fs::write(lrc, lyric).await;
        }
    }
    Ok(path)
}

#[tauri::command]
pub async fn download(app: AppHandle, songs: Vec<Song>, dir: String) -> DownloadResult {
    let dir_path = PathBuf::from(&dir);
    if tokio::fs::create_dir_all(&dir_path).await.is_err() {
        return DownloadResult {
            success: 0,
            failed: vec!["无法创建保存目录".to_string()],
            dir,
        };
    }

    let total = songs.len();
    let done = Arc::new(AtomicUsize::new(0));
    let success = Arc::new(AtomicUsize::new(0));
    let failed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let tasks = songs.into_iter().map(|song| {
        let dir_path = dir_path.clone();
        let app = app.clone();
        let done = done.clone();
        let success = success.clone();
        let failed = failed.clone();
        let total = total;
        async move {
            let label = format!("{} - {}", song.song_name, song.singers);
            match save_song(&song, &dir_path).await {
                Ok(_) => {
                    success.fetch_add(1, Ordering::SeqCst);
                }
                Err(err) => {
                    failed
                        .lock()
                        .unwrap()
                        .push(format!("{}（{}）", label, err));
                }
            }
            let current_done = done.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = app.emit(
                "dl-progress",
                ProgressEvent {
                    done: current_done,
                    total,
                    current: label,
                    status: "done".to_string(),
                },
            );
        }
    });

    stream::iter(tasks).buffer_unordered(4).collect::<Vec<_>>().await;

    let failed_list = failed.lock().unwrap().clone();
    DownloadResult {
        success: success.load(Ordering::SeqCst),
        failed: failed_list,
        dir,
    }
}

#[tauri::command]
pub fn default_dir() -> String {
    #[cfg(target_os = "macos")]
    let dir = {
        // macOS 不允许写入 .app 包内部，放到 ~/Music/MusicDownload
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join("Music").join("MusicDownload")
    };
    #[cfg(not(target_os = "macos"))]
    let dir = {
        let base = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("已下载音乐")
    };
    let _ = std::fs::create_dir_all(&dir);
    dir.to_string_lossy().to_string()
}

#[tauri::command]
pub async fn pick_dir(app: AppHandle, current: Option<String>) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file();
    if let Some(current) = current.filter(|c| !c.trim().is_empty()) {
        builder = builder.set_directory(current);
    }
    builder.pick_folder(move |folder| {
        let _ = tx.send(folder.map(|p| p.to_string()));
    });
    rx.await.ok().flatten()
}

#[tauri::command]
pub fn reveal(path: String) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}
