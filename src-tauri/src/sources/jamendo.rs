// 移植自 musicdl/modules/sources/jamendo.py（Jamendo 音源）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// musicdl 采用 PolyForm Noncommercial 1.0.0 许可，仅限非商业用途。
// 搜索走 https://www.jamendo.com/api/search，需 x-jam-version 与 x-jam-call
// 签名（$sha1(path+rand)*rand~）；下载优先 flac 直链，失败再退 mp3/ogg。
use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use sha1::{Digest, Sha1};

const SOURCE: &str = "JamendoMusicClient";
const XJAM_VERSION: &str = "4rkl5f";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

static PLAYLIST_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"/playlist/([^/?#]+)").unwrap());
static TIME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(?:(\d{1,2}):)?(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://www.jamendo.com/search?q=musicdl"),
        ("x-jam-version", XJAM_VERSION),
        ("x-requested-with", "XMLHttpRequest"),
    ])
}

fn download_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

/// 生成 x-jam-call：$sha1(path+rand)*rand~
fn xjam_call(path: &str) -> String {
    let rnd = format!("{}", rand::random::<f64>());
    let mut material = String::with_capacity(path.len() + rnd.len());
    material.push_str(path);
    material.push_str(&rnd);
    let digest = Sha1::digest(material.as_bytes());
    format!("${}*{}~", hex::encode(digest.as_slice()), rnd)
}

fn call_headers(path: &str) -> http::Headers {
    let mut h = api_headers();
    h.insert("x-jam-call".to_string(), xjam_call(path));
    h
}

fn build_url(base: &str, pairs: &[(&str, &str)]) -> String {
    let mut query = crate::http::Qs::new();
    for (k, v) in pairs {
        query.append_pair(k, v);
    }
    format!("{}?{}", base, query.finish())
}

/// 去掉空行与纯时间戳行。
fn clean_lrc(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = normalized
        .split('\n')
        .map(|raw| raw.trim_end_matches('\u{feff}').trim().to_string())
        .filter(|line| !line.is_empty())
        .filter(|line| {
            !TIME_RE
                .find(line)
                .map(|m| m.as_str().len() == line.len())
                .unwrap_or(false)
        })
        .collect();
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// 拉取单曲详情，主要为了歌词与兜底字段。
async fn fetch_track(track_id: &str) -> Value {
    let url = build_url("https://www.jamendo.com/api/tracks", &[("id[]", track_id)]);
    match http::get_json(&url, &call_headers("/api/tracks")).await {
        Ok(v) => v
            .as_array()
            .and_then(|arr| arr.first().cloned())
            .unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

fn push_nested(out: &mut Vec<String>, source: &Value, outer: &str, inner: &str) {
    if let Some(url) = source
        .get(outer)
        .and_then(|obj| obj.get(inner))
        .and_then(|v| v.as_str())
    {
        if url.starts_with("http") && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
}

/// 与 Python 一致的候选顺序：flac 直链 -> stream/download 各码率。
fn candidate_urls(search: &Value, detail: &Value, track_id: &str) -> Vec<String> {
    let mut out = vec![format!(
        "https://prod-1.storage.jamendo.com/download/track/{}/flac/",
        track_id
    )];
    for (outer, inner) in [
        ("stream", "flac"),
        ("download", "flac"),
        ("stream", "mp33"),
        ("stream", "mp32"),
        ("download", "mp3"),
        ("stream", "mp3"),
        ("stream", "ogg"),
        ("download", "ogg"),
    ] {
        push_nested(&mut out, detail, outer, inner);
    }
    for (outer, inner) in [
        ("download", "mp3"),
        ("stream", "mp3"),
        ("download", "ogg"),
        ("stream", "ogg"),
    ] {
        push_nested(&mut out, search, outer, inner);
    }
    out
}

fn nested_name(v: &Value, outer: &str) -> String {
    v.get(outer)
        .and_then(|o| o.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .to_string()
}

fn nested_id(v: &Value, outer: &str) -> String {
    let node = match v.get(outer) {
        Some(node) => node,
        None => return String::new(),
    };
    if let Some(id) = node.get("id") {
        if let Some(s) = id.as_str() {
            return s.to_string();
        }
        return id.to_string();
    }
    String::new()
}

async fn build_song(item: &Value) -> Result<Song> {
    let track_id = str_field(item, &["id"]);
    if track_id.is_empty() {
        return Err(anyhow!("Jamendo 结果缺少 id"));
    }
    let detail = fetch_track(&track_id).await;

    let mut song = Song::new(SOURCE);
    song.identifier = track_id.clone();

    let mut name = str_field(item, &["name"]);
    if name.is_empty() {
        name = str_field(&detail, &["name"]);
    }
    song.song_name = legalize(Some(name.as_str()));
    if song.song_name.is_empty() {
        return Err(anyhow!("Jamendo 歌曲名为空"));
    }

    let mut singer = nested_name(item, "artist");
    if singer.is_empty() {
        singer = nested_name(&detail, "artist");
    }
    song.singers = legalize(Some(singer.as_str()));

    let mut album = nested_name(item, "album");
    if album.is_empty() {
        album = nested_name(&detail, "album");
    }
    song.album = legalize(Some(album.as_str()));

    let mut album_id = nested_id(item, "album");
    if album_id.is_empty() {
        album_id = str_field(item, &["albumId"]);
    }
    if album_id.is_empty() {
        album_id = str_field(&detail, &["albumId"]);
    }
    if !album_id.is_empty() && album_id != "null" {
        song.cover_url = Some(format!(
            "https://usercontent.jamendo.com?type=album&id={}&width=300&trackid={}",
            album_id, track_id
        ));
    }

    let mut duration = i64_field(item, &["duration"]).max(0) as u64;
    if duration == 0 {
        duration = i64_field(&detail, &["duration"]).max(0) as u64;
    }
    song.duration_s = duration;
    song.duration = hms(duration);

    let lyric_text = str_field(&detail, &["lyrics"])
        .replace("<br />", "\n")
        .replace("<br/>", "\n");
    song.lyric = clean_lrc(&lyric_text);

    let mut probe = None;
    for url in candidate_urls(item, &detail, &track_id) {
        let result = http::probe(&url, &download_headers()).await;
        if result.ok && !result.ext.is_empty() {
            probe = Some(result);
            break;
        }
    }
    let probe = probe.ok_or_else(|| anyhow!("Jamendo 音频地址不可用"))?;
    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.headers = download_headers();
    Ok(song)
}

/// 搜索 Jamendo，返回已带可下载地址的歌曲。
pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let size = ctx.limit.clamp(1, 100);
    let size_text = size.to_string();
    let url = build_url(
        "https://www.jamendo.com/api/search",
        &[
            ("query", keyword),
            ("type", "track"),
            ("limit", size_text.as_str()),
            ("identities", "www"),
            ("offset", "0"),
        ],
    );
    let resp = http::get_json(&url, &call_headers("/api/search")).await?;
    let list = resp.as_array().cloned().unwrap_or_default();

    let items: Vec<(usize, Value)> = list.into_iter().take(size).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(items)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).take(size).collect())
}

/// 解析 Jamendo 歌单（https://www.jamendo.com/playlist/<id>）。
pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let playlist_id = PLAYLIST_RE
        .captures(url)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("无法从链接中解析 Jamendo 歌单 ID: {url}"))?;
    let api = build_url(
        "https://www.jamendo.com/api/playlists",
        &[("id[]", playlist_id.as_str())],
    );
    let resp = http::get_json(&api, &call_headers("/api/playlists")).await?;
    let tracks = resp
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|p| p.get("tracks"))
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();

    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    let items: Vec<(usize, Value)> = tracks.into_iter().take(max).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(items)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}
