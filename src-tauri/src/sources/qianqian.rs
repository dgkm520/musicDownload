// 移植自 musicdl modules/sources/qianqian.py
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），许可协议 PolyForm Noncommercial 1.0.0。
// 本文件仅用于非商业用途，商用请联系原作者授权。
// 限制：tracklink 接口对部分曲目要求登录态，匿名拿不到直链的曲目直接丢弃。

use crate::http;
use crate::song::Song;
use crate::sources::{str_field, Ctx};
use crate::util::{byte2mb, hms, legalize, now_secs};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use md5::{Digest, Md5};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;

const SOURCE: &str = "QianqianMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const APPID: &str = "16073360";
const SECRET: &str = "0b50b02fd0d73a9c4c8c3a781c30845f";
/// 音质档位，从高到低依次尝试。
const QUALITIES: [&str; 4] = ["3000", "320", "128", "64"];

/// 只含时间轴、没有歌词文本的行，清洗时丢弃。
static LRC_TIMESTAMP_ONLY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\[(\d{2}:)?\d{2}:\d{2}(\.\d{1,3})?\]$").unwrap());
/// 从歌词里回捞歌手名。
static LRC_ARTIST: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[ar:(.*?)\]").unwrap());

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Accept", "*/*"),
        ("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8"),
        ("Referer", "https://music.91q.com/player"),
        ("Origin", "https://music.91q.com"),
        ("from", "web"),
        ("sec-fetch-site", "same-origin"),
        ("sec-fetch-mode", "cors"),
        ("sec-fetch-dest", "empty"),
    ])
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

/// 追加 timestamp 与 sign（键名排序后拼接 + 固定密钥做 md5），返回完整 URL。
fn signed_url(base: &str, mut params: Vec<(String, String)>) -> String {
    params.push(("timestamp".to_string(), now_secs().to_string()));
    params.sort_by(|a, b| a.0.cmp(&b.0));
    let joined: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
    let mut hasher = Md5::new();
    hasher.update(format!("{}{}", joined.join("&"), SECRET).as_bytes());
    let sign = hex::encode(hasher.finalize());
    let mut query = crate::http::Qs::new();
    for (k, v) in &params {
        query.append_pair(k, v);
    }
    query.append_pair("sign", &sign);
    format!("{}?{}", base, query.finish())
}

/// 清理歌词：去掉 BOM、零宽字符与仅剩时间轴的空白行。
fn clean_lrc(text: &str) -> Option<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = Vec::new();
    for raw in normalized.split('\n') {
        let line = raw.trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\u{feff}' | '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{00a0}'
                )
        });
        if line.is_empty() || LRC_TIMESTAMP_ONLY.is_match(line) {
            continue;
        }
        lines.push(line);
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

async fn fetch_lyric(item: &Value) -> Option<String> {
    let lyric_url = str_field(item, &["lyric"]);
    let lyric_url = lyric_url.trim();
    if !lyric_url.starts_with("http") {
        return None;
    }
    let text = http::get_text(lyric_url, &api_headers()).await.ok()?;
    clean_lrc(&text)
}

/// 逐档音质取直链：返回 (下载地址, 下载响应体)。
async fn fetch_track_link(song_id: &str) -> Option<(String, Value)> {
    for quality in QUALITIES {
        let api = signed_url(
            "https://music.91q.com/v1/song/tracklink",
            vec![
                ("TSID".to_string(), song_id.to_string()),
                ("appid".to_string(), APPID.to_string()),
                ("rate".to_string(), quality.to_string()),
            ],
        );
        let resp = match http::get_json(&api, &api_headers()).await {
            Ok(v) => v,
            Err(_) => continue,
        };
        let data = resp.get("data").cloned().unwrap_or(Value::Null);
        let mut path = str_field(&data, &["path"]);
        if path.trim().is_empty() {
            path = str_field(
                data.get("trail_audio_info").unwrap_or(&Value::Null),
                &["path"],
            );
        }
        let path = path.trim().to_string();
        if !path.starts_with("http") {
            continue;
        }
        return Some((path, data));
    }
    None
}

fn singers_of(item: &Value) -> String {
    let joined = item
        .get("artist")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|a| str_field(a, &["name"]))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    legalize(Some(&joined))
}

/// 解析单首：取直链并探测，失败返回错误（由上层丢弃）。
async fn build_song(item: &Value) -> Result<Song> {
    let song_id = str_field(item, &["TSID"]);
    if song_id.trim().is_empty() {
        return Err(anyhow!("缺少 TSID"));
    }
    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();
    song.song_name = legalize(Some(&str_field(item, &["title"])));
    song.singers = singers_of(item);
    song.album = legalize(Some(&str_field(item, &["albumTitle"])));
    let cover = str_field(item, &["pic"]);
    if cover.starts_with("http") {
        song.cover_url = Some(cover);
    }
    if song.song_name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }
    let duration = crate::sources::i64_field(item, &["duration"]).max(0) as u64;
    if duration > 0 {
        song.duration_s = duration;
    }

    let (url, data) = fetch_track_link(&song_id)
        .await
        .ok_or_else(|| anyhow!("千千未返回可下载地址"))?;
    let headers = dl_headers();
    let probe = http::probe(&url, &headers).await;
    if !probe.ok || probe.ext.is_empty() {
        return Err(anyhow!("千千音频地址不可用: {}", probe.reason));
    }
    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    let link_duration = crate::sources::i64_field(&data, &["duration"]).max(0) as u64;
    if link_duration > 0 {
        song.duration_s = link_duration;
    }
    song.duration = hms(song.duration_s);

    song.lyric = fetch_lyric(item).await;
    if song.singers.is_empty() || song.singers == "NULL" {
        if let Some(caps) = song.lyric.as_deref().and_then(|l| LRC_ARTIST.captures(l)) {
            let name = caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string();
            if !name.trim().is_empty() && name.trim() != "NULL" {
                song.singers = legalize(Some(&name));
            }
        }
    }
    song.headers = headers;
    Ok(song)
}

/// 并发解析并按原始顺序输出。
async fn build_all(items: Vec<Value>, cap: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = items.into_iter().take(cap).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    songs.into_iter().map(|(_, s)| s).collect()
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let page_size = ctx.limit.clamp(1, 100);
    let api = signed_url(
        "https://music.91q.com/v1/search",
        vec![
            ("word".to_string(), keyword.to_string()),
            ("type".to_string(), "1".to_string()),
            ("pageNo".to_string(), "1".to_string()),
            ("pageSize".to_string(), page_size.to_string()),
            ("appid".to_string(), APPID.to_string()),
        ],
    );
    let resp = http::get_json(&api, &api_headers()).await?;
    let list = resp
        .get("data")
        .and_then(|d| d.get("typeTrack"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let songs = build_all(list, page_size).await;
    Ok(songs.into_iter().take(ctx.limit).collect())
}

/// 从歌单链接里取歌单 ID：支持 /tracklist/xxx.html 与 ?id=xxx。
fn parse_playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if (k == "id" || k == "playlistId") && !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    let last = parsed
        .path_segments()?
        .filter(|s| !s.trim().is_empty())
        .last()?
        .trim_end_matches(".html")
        .trim_end_matches(".htm");
    if last.is_empty() {
        None
    } else {
        Some(last.to_string())
    }
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let playlist_id =
        parse_playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析千千歌单 ID: {url}"))?;
    let mut tracks: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut total = 0usize;
    for page in 1..=20 {
        let api = signed_url(
            "https://music.91q.com/v1/tracklist/info",
            vec![
                ("pageNo".to_string(), page.to_string()),
                ("pageSize".to_string(), "50".to_string()),
                ("appid".to_string(), APPID.to_string()),
                ("id".to_string(), playlist_id.clone()),
            ],
        );
        let resp = match http::get_json(&api, &api_headers()).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let data = resp.get("data").cloned().unwrap_or(Value::Null);
        let page_total = crate::sources::i64_field(&data, &["trackCount"]).max(0) as usize;
        if page_total > 0 {
            total = page_total;
        }
        let list = data
            .get("trackList")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if list.is_empty() {
            break;
        }
        for item in list {
            let key = str_field(&item, &["TSID"]);
            if key.is_empty() || !seen.insert(key) {
                continue;
            }
            tracks.push(item);
        }
        if total > 0 && tracks.len() >= total {
            break;
        }
    }
    let cap = ctx.limit.saturating_mul(10).max(ctx.limit);
    let songs = build_all(tracks, cap).await;
    Ok(songs.into_iter().take(cap).collect())
}
