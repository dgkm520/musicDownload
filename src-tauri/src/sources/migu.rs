// 移植自 musicdl modules/sources/migu.py
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），许可协议 PolyForm Noncommercial 1.0.0。
// 本文件仅用于非商业用途，商用请联系原作者授权。
// 限制：听歌地址接口可能返回加密体（magic 0xab cd 01），解密失败时退回官方匿名兜底地址。

use crate::http;
use crate::song::Song;
use crate::sources::{field, i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;

const SOURCE: &str = "MiguMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const MIGU_KEY: &[u8; 32] = b"Jk8qzuePiJ1qE3mDYhLQ3T73DtDoAhLP";
const MAGIC: [u8; 3] = [0xab, 0xcd, 0x01];

/// 只含时间轴、没有歌词文本的行，清洗时丢弃。
static LRC_TIMESTAMP_ONLY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\[(\d{2}:)?\d{2}:\d{2}(\.\d{1,3})?\]$").unwrap());

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Accept", "application/json, text/plain, */*"),
        ("Origin", "https://h5.nf.migu.cn"),
        ("Referer", "https://h5.nf.migu.cn/"),
        ("ua", "Android_migu"),
        ("version", "6.8.8"),
        ("channel", "014021I"),
        ("subchannel", "014021I"),
    ])
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

/// 解析音频体积字段（单位 MB，部分字段带 "MB" 后缀）。
fn quality_size(meta: &Value) -> f64 {
    let text = str_field(meta, &["size", "iosSize", "androidSize", "isize", "asize"]);
    text.trim()
        .trim_end_matches("MB")
        .trim()
        .parse::<f64>()
        .unwrap_or(0.0)
}

/// 解密咪咕的下发体：首字节为 seed，之后逐字节做 (byte + seed - key) 运算。
fn decrypt_body(raw: &[u8]) -> Option<Value> {
    if raw.len() < 5 {
        return None;
    }
    let seed = raw[3];
    let mut plain = Vec::with_capacity(raw.len() - 4);
    for (idx, byte) in raw[4..].iter().enumerate() {
        let key = MIGU_KEY[idx % MIGU_KEY.len()];
        plain.push(byte.wrapping_add(seed).wrapping_sub(key));
    }
    let text = String::from_utf8_lossy(&plain).to_string();
    http::parse_json_lenient(&text).ok()
}

/// 请求听歌地址接口，兼容明文与加密两种响应。
async fn fetch_listen(
    content_id: &str,
    copyright_id: &str,
    format_type: &str,
    resource_type: &str,
) -> Option<Value> {
    let api = {
        let mut query = crate::http::Qs::new();
        query.append_pair("contentId", content_id);
        query.append_pair("copyrightId", copyright_id);
        query.append_pair("resourceType", resource_type);
        query.append_pair("netType", "01");
        query.append_pair("toneFlag", format_type);
        query.append_pair("scene", "");
        query.append_pair("lowerQualityContentId", content_id);
        format!(
            "https://c.musicapp.migu.cn/strategy/listen-url/h5/v2.4?{}",
            query.finish()
        )
    };
    let headers = http::headers(&[
        ("User-Agent", UA),
        ("Accept", "application/json, text/plain, */*"),
        ("Content-Type", "application/json;charset=UTF-8"),
        ("birth", "h5page"),
        ("signature", "1"),
    ]);
    let resp = http::get(&api, &headers).await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let by_header = resp
        .headers()
        .get("signature")
        .and_then(|v| v.to_str().ok())
        == Some("1");
    let raw = resp.bytes().await.ok()?;
    let by_magic = raw.starts_with(&MAGIC);
    if by_header || by_magic {
        decrypt_body(&raw)
    } else {
        let text = String::from_utf8_lossy(&raw).to_string();
        http::parse_json_lenient(&text).ok()
    }
}

/// 官方兜底播放地址（匿名可用的直链写法）。
fn fallback_url(
    content_id: &str,
    copyright_id: &str,
    format_type: &str,
    resource_type: &str,
) -> String {
    format!(
        "https://app.pd.nf.migu.cn/MIGUM3.0/v1.0/content/sub/listenSong.do?channel=mx&copyrightId={}&contentId={}&toneFlag={}&resourceType={}&userId=15548614588710179085069&netType=00",
        copyright_id, content_id, format_type, resource_type
    )
}

/// 从多个封面字段里取值，并补全成绝对地址。
fn cover_of(item: &Value) -> Option<String> {
    let from_items = item
        .get("imgItems")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|last| last.get("img"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string());
    let raw = from_items.filter(|s| !s.is_empty()).or_else(|| {
        field(item, &["img3", "img2", "img1"])
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    })?;
    if raw.starts_with("http") {
        Some(raw)
    } else if raw.starts_with('/') {
        Some(format!("https://d.musicapp.migu.cn{}", raw))
    } else {
        Some(format!("https://d.musicapp.migu.cn/{}", raw))
    }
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

/// 补充歌词：优先用搜索结果里的 lyricUrl，其次走 PC 端听歌接口。
async fn fetch_lyric(item: &Value, content_id: &str, copyright_id: &str) -> Option<String> {
    let mut lyric_url = str_field(item, &["lyricUrl"]);
    if lyric_url.trim().is_empty() {
        let api = format!(
            "https://app.c.nf.migu.cn/MIGUM3.0/strategy/pc/listen/v1.0?scene=&netType=01&resourceType=2&copyrightId={}&contentId={}&toneFlag=PQ",
            copyright_id, content_id
        );
        if let Ok(v) = http::get_json(&api, &api_headers()).await {
            lyric_url = str_field(v.get("data").unwrap_or(&Value::Null), &["lrcUrl"]);
        }
    }
    let lyric_url = lyric_url.trim();
    if lyric_url.is_empty() || !lyric_url.starts_with("http") {
        return None;
    }
    let headers = http::headers(&[("User-Agent", UA), ("Referer", "https://y.migu.cn/")]);
    let text = http::get_text(lyric_url, &headers).await.ok()?;
    clean_lrc(&text)
}

/// 汇总 rateFormats / newRateFormats / audioFormats，按体积从大到小排序。
fn quality_candidates(item: &Value) -> Vec<Value> {
    let mut list: Vec<Value> = Vec::new();
    for key in ["rateFormats", "newRateFormats", "audioFormats"] {
        if let Some(arr) = item.get(key).and_then(|v| v.as_array()) {
            list.extend(arr.iter().cloned());
        }
    }
    list.sort_by(|a, b| {
        quality_size(b)
            .partial_cmp(&quality_size(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list
}

/// 解析单首：逐档音质试取直链，探测通过才算可用。
async fn build_song(item: &Value) -> Result<Song> {
    let content_id = str_field(item, &["contentId"]);
    let copyright_id = str_field(item, &["copyrightId"]);
    if content_id.is_empty() || copyright_id.is_empty() {
        return Err(anyhow!("缺少 contentId/copyrightId"));
    }
    let mut song = Song::new(SOURCE);
    song.identifier = content_id.clone();
    song.song_name = legalize(Some(&str_field(item, &["name", "songName"])));
    let singers: Vec<String> = item
        .get("singers")
        .or_else(|| item.get("singerList"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|s| str_field(s, &["name"]))
                .filter(|s| !s.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    song.singers = legalize(Some(&singers.join(", ")));
    let album_name = {
        let direct = str_field(item, &["album", "albumName"]);
        if !direct.trim().is_empty() {
            direct
        } else {
            item.get("albums")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|a| str_field(a, &["name"]))
                        .filter(|s| !s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default()
        }
    };
    song.album = legalize(Some(&album_name));
    song.cover_url = cover_of(item);
    if song.song_name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }

    let headers = dl_headers();
    let mut resolved = false;
    for quality in quality_candidates(item) {
        let format_type = str_field(&quality, &["formatType"]);
        let resource_type = str_field(&quality, &["resourceType"]);
        if format_type.is_empty() || resource_type.is_empty() || format_type == "Z3D" {
            // Z3D 是加密音质，无法直接播放
            continue;
        }
        let download =
            match fetch_listen(&content_id, &copyright_id, &format_type, &resource_type).await {
                Some(v) => v,
                None => continue,
            };
        let mut url = download
            .get("data")
            .and_then(|d| d.get("url"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() {
            url = fallback_url(&content_id, &copyright_id, &format_type, &resource_type);
        }
        // 咪咕部分音质直链为 128K，统一替换成 320K 地址
        let url = url.replace("/MP3_128_16_Stero/", "/MP3_320_16_Stero/");
        if !url.starts_with("http") {
            continue;
        }
        let probe = http::probe(&url, &headers).await;
        if !probe.ok || probe.ext.is_empty() {
            continue;
        }
        song.download_url = probe.final_url;
        song.ext = probe.ext;
        song.file_size_bytes = probe.size;
        song.file_size = byte2mb(probe.size);
        let duration = i64_field(
            download
                .get("data")
                .and_then(|d| d.get("song"))
                .unwrap_or(&Value::Null),
            &["duration"],
        );
        if duration > 0 {
            song.duration_s = duration as u64;
        }
        resolved = true;
        break;
    }
    if !resolved {
        return Err(anyhow!("咪咕未取到可用直链"));
    }
    if song.duration_s == 0 {
        let seconds = i64_field(item, &["duration", "length"]);
        if seconds > 0 {
            song.duration_s = seconds as u64;
        }
    }
    song.duration = hms(song.duration_s);
    song.lyric = fetch_lyric(item, &content_id, &copyright_id).await;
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
    let api = {
        let page_size_text = page_size.to_string();
        let mut query = crate::http::Qs::new();
        query.append_pair("text", keyword);
        query.append_pair("pageNo", "1");
        query.append_pair("pageSize", &page_size_text);
        query.append_pair("isCopyright", "1");
        query.append_pair("sort", "1");
        query.append_pair(
            "searchSwitch",
            "{\"song\":1,\"album\":0,\"singer\":0,\"tagSong\":1,\"mvSong\":0,\"bestShow\":1}",
        );
        format!(
            "https://c.musicapp.migu.cn/v1.0/content/search_all.do?{}",
            query.finish()
        )
    };
    let resp = http::get_json(&api, &api_headers()).await?;
    let list = resp
        .get("songResultData")
        .and_then(|d| d.get("result"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let songs = build_all(list, page_size).await;
    Ok(songs.into_iter().take(ctx.limit).collect())
}

/// 从歌单链接里取 playlistId：支持 #/playlist?playlistId=xxx 与 .../playlist/xxx。
fn parse_playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if let Some(fragment) = parsed.fragment() {
        if let Some(query) = fragment.split_once('?').map(|(_, q)| q) {
            for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
                if k == "playlistId" && !v.trim().is_empty() {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    for (k, v) in parsed.query_pairs() {
        if k == "playlistId" && !v.trim().is_empty() {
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
        parse_playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析咪咕歌单 ID: {url}"))?;
    let mut tracks: Vec<Value> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut total = 0usize;
    for page in 1..=20 {
        let api = format!(
            "https://app.c.nf.migu.cn/MIGUM3.0/resource/playlist/song/v2.0?pageNo={}&pageSize=50&playlistId={}",
            page, playlist_id
        );
        let resp = match http::get_json(&api, &api_headers()).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let data = resp.get("data").cloned().unwrap_or(Value::Null);
        let page_total = i64_field(&data, &["totalCount"]).max(0) as usize;
        if page_total > 0 {
            total = page_total;
        }
        let list = data
            .get("songList")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if list.is_empty() {
            break;
        }
        for item in list {
            let key = str_field(&item, &["contentId"]);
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
