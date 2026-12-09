// 移植自 musicdl（musicdl/modules/sources/soundcloud.py 与 utils/soundcloudutils.py）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// 许可：PolyForm Noncommercial 1.0.0
// 限制：只取 progressive 直链；HLS(ctr-/cbc-) 需要 Widevine 解密与分片合并，本移植未实现。
// client_id 从首页 JS 动态抓取，抓不到则返回空列表。

use crate::http;
use crate::song::Song;
use crate::sources::{str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::Result;
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;

const SOURCE: &str = "SoundCloudMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const HOME: &str = "https://soundcloud.com/";

static CLIENT_ID: Lazy<tokio::sync::Mutex<Option<String>>> =
    Lazy::new(|| tokio::sync::Mutex::new(None));
static SCRIPT_SRC: Lazy<Regex> = Lazy::new(|| Regex::new(r#"<script[^>]+src="([^"]+)""#).unwrap());
static CLIENT_ID_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"client_id\s*:\s*"([0-9a-zA-Z]{32})""#).unwrap());

fn headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Referer", HOME)])
}

/// 在 URL 上追加查询参数（保留已有参数）。
fn api_url(base: &str, params: &[(&str, &str)]) -> String {
    match url::Url::parse(base) {
        Ok(mut parsed) => {
            {
                let mut pairs = parsed.query_pairs_mut();
                for (key, value) in params {
                    pairs.append_pair(key, value);
                }
            }
            parsed.to_string()
        }
        Err(_) => base.to_string(),
    }
}

/// 按 musicdl 的做法：拉首页，倒序检查 script，从 JS 里找 client_id。
async fn scrape_client_id(h: &http::Headers) -> Option<String> {
    let html = http::get_text(HOME, h).await.ok()?;
    let mut srcs: Vec<String> = SCRIPT_SRC
        .captures_iter(&html)
        .filter_map(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
        .collect();
    srcs.reverse();
    for src in srcs.into_iter().take(12) {
        if !src.starts_with("http") {
            continue;
        }
        let js = match http::get_text(&src, h).await {
            Ok(text) => text,
            Err(_) => continue,
        };
        if let Some(found) = CLIENT_ID_RE
            .captures(&js)
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str().to_string())
        {
            return Some(found);
        }
    }
    None
}

async fn client_id() -> Option<String> {
    {
        let guard = CLIENT_ID.lock().await;
        if let Some(cid) = guard.as_ref() {
            return Some(cid.clone());
        }
    }
    let cid = scrape_client_id(&headers()).await;
    let mut guard = CLIENT_ID.lock().await;
    if cid.is_some() {
        *guard = cid.clone();
    }
    cid
}

async fn fetch_track(track_id: &str, cid: &str) -> Option<Value> {
    let url = api_url(
        &format!("https://api-v2.soundcloud.com/tracks/{}", track_id),
        &[("client_id", cid)],
    );
    http::get_json(&url, &headers()).await.ok()
}

/// 取得可直连下载的候选地址（原始文件优先，其次 progressive 转码，按音质降序）。
async fn collect_candidates(track: &Value, cid: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let track_id = str_field(track, &["id"]);

    let downloadable = track
        .get("downloadable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let has_left = track
        .get("has_downloads_left")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if downloadable && has_left && !track_id.is_empty() {
        let url = api_url(
            &format!("https://api-v2.soundcloud.com/tracks/{}/download", track_id),
            &[("client_id", cid)],
        );
        if let Ok(value) = http::get_json(&url, &headers()).await {
            let original = str_field(&value, &["redirectUri"]);
            if original.starts_with("http") {
                candidates.push(original);
            }
        }
    }

    let transcodings: Vec<Value> = track
        .get("media")
        .and_then(|m| m.get("transcodings"))
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    let auth = track
        .get("track_authorization")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut progressive: Vec<(i32, String)> = Vec::new();
    for transcoding in transcodings {
        let protocol = transcoding
            .get("format")
            .and_then(|f| f.get("protocol"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        // ctr-/cbc- 为 DRM 分片流，hls 为普通分片流，本地无法合并解密，直接跳过。
        if protocol != "progressive" {
            continue;
        }
        let stream_url = transcoding
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !stream_url.starts_with("http") {
            continue;
        }
        let mut params: Vec<(&str, &str)> = vec![("client_id", cid)];
        if !auth.is_empty() {
            params.push(("track_authorization", auth.as_str()));
        }
        let url = api_url(&stream_url, &params);
        if let Ok(value) = http::get_json(&url, &headers()).await {
            let media = str_field(&value, &["url"]);
            if media.starts_with("http") {
                let quality = transcoding
                    .get("quality")
                    .and_then(|q| q.as_str())
                    .unwrap_or("sq")
                    .to_lowercase();
                let score = match quality.as_str() {
                    "hq" => 2,
                    "sq" => 1,
                    _ => 0,
                };
                progressive.push((score, media));
            }
        }
    }
    progressive.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.extend(progressive.into_iter().map(|(_, url)| url));
    candidates
}

async fn build_song(mut track: Value, cid: &str) -> Option<Song> {
    let track_id = str_field(&track, &["id"]);
    if track_id.is_empty() {
        return None;
    }
    let has_transcodings = track
        .get("media")
        .and_then(|m| m.get("transcodings"))
        .and_then(|t| t.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    if !has_transcodings {
        if let Some(detail) = fetch_track(&track_id, cid).await {
            track = detail;
        }
    }

    let candidates = collect_candidates(&track, cid).await;
    if candidates.is_empty() {
        return None;
    }

    let headers = dl_headers();
    let mut picked: Option<(String, http::Probe)> = None;
    for url in candidates {
        let probe = http::probe(&url, &headers).await;
        if probe.ok && !probe.ext.is_empty() && http::is_audio_ext(&probe.ext) {
            picked = Some((url, probe));
            break;
        }
    }
    let (_, probe) = picked?;

    let title = str_field(&track, &["title"]);
    if title.trim().is_empty() {
        return None;
    }
    let publisher_artist = track
        .get("publisher_metadata")
        .map(|p| str_field(p, &["artist"]))
        .unwrap_or_default();
    let artist = if publisher_artist.trim().is_empty() {
        track
            .get("user")
            .map(|u| str_field(u, &["username"]))
            .unwrap_or_default()
    } else {
        publisher_artist
    };
    let album = track
        .get("publisher_metadata")
        .map(|p| str_field(p, &["album_title"]))
        .unwrap_or_default();
    let artwork = str_field(&track, &["artwork_url"]);
    let duration_s = (track
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .max(0.0)
        / 1000.0) as u64;

    let mut song = Song::new(SOURCE);
    song.identifier = track_id;
    song.song_name = legalize(Some(&title));
    song.singers = legalize(Some(&artist));
    song.album = legalize(Some(&album));
    song.cover_url = if artwork.starts_with("http") {
        Some(artwork)
    } else {
        None
    };
    song.duration_s = duration_s;
    song.duration = hms(duration_s);
    song.ext = probe.ext.clone();
    song.codec = Some(probe.ext.clone());
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.download_url = probe.final_url.clone();
    song.headers = headers;
    Some(song)
}

async fn build_many(tracks: Vec<Value>, cid: &str, limit: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = tracks.into_iter().enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, track)| async move { (idx, build_song(track, cid).await) })
        .buffer_unordered(4)
        .filter_map(|(idx, song)| async move { song.map(|s| (idx, s)) })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    songs
        .into_iter()
        .take(limit)
        .map(|(_, song)| song)
        .collect()
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let cid = match client_id().await {
        Some(cid) => cid,
        None => return Ok(Vec::new()),
    };
    let limit_text = limit.to_string();
    let full: Vec<(&str, &str)> = vec![
        ("q", keyword),
        ("sc_a_id", "ab15798461680579b387acf67441b40149e528cd"),
        ("facet", "genre"),
        ("client_id", cid.as_str()),
        ("limit", limit_text.as_str()),
        ("offset", "0"),
        ("linked_partitioning", "1"),
        ("app_locale", "en"),
    ];
    let minimal: Vec<(&str, &str)> = vec![
        ("q", keyword),
        ("client_id", cid.as_str()),
        ("limit", limit_text.as_str()),
        ("offset", "0"),
        ("linked_partitioning", "1"),
    ];

    let mut tracks: Vec<Value> = Vec::new();
    let mut last_error: Option<String> = None;
    let mut any_ok = false;
    for params in [full, minimal] {
        let url = api_url("https://api-v2.soundcloud.com/search/tracks", &params);
        let value = match http::get_json(&url, &headers()).await {
            Ok(v) => v,
            Err(err) => {
                last_error = Some(err.to_string());
                continue;
            }
        };
        any_ok = true;
        let collection = value
            .get("collection")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();
        if !collection.is_empty() {
            tracks = collection;
            break;
        }
    }
    if tracks.is_empty() {
        // 请求全部失败通常意味着 client_id 失效或接口要求 oauth_token。
        if !any_ok {
            return Err(anyhow::anyhow!(
                "SoundCloud 搜索接口不可用（client_id 可能失效）: {}",
                http::truncate(last_error.as_deref().unwrap_or("无响应"), 120)
            ));
        }
        return Ok(Vec::new());
    }
    tracks.truncate(limit);
    Ok(build_many(tracks, &cid, limit).await)
}

fn playlist_host_ok(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_lowercase()))
        .map(|h| h.ends_with("soundcloud.com") || h.ends_with("sndcdn.com"))
        .unwrap_or(false)
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    if !playlist_host_ok(url) {
        return Ok(Vec::new());
    }
    let cid = match client_id().await {
        Some(cid) => cid,
        None => return Ok(Vec::new()),
    };
    let resolve = api_url(
        "https://api-v2.soundcloud.com/resolve",
        &[("url", url), ("client_id", cid.as_str())],
    );
    let value = match http::get_json(&resolve, &headers()).await {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };
    let raw_tracks = value
        .get("tracks")
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    if raw_tracks.is_empty() {
        return Ok(Vec::new());
    }

    let max = ctx.limit.max(1).saturating_mul(10);
    let mut tracks: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in raw_tracks.into_iter().take(max) {
        if item.is_object() {
            let id = str_field(&item, &["id"]);
            if id.is_empty() {
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            tracks.push(item);
        } else {
            let id = match item.as_i64() {
                Some(v) => v.to_string(),
                None => continue,
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            if let Some(detail) = fetch_track(&id, &cid).await {
                tracks.push(detail);
            }
        }
    }
    Ok(build_many(tracks, &cid, max).await)
}
