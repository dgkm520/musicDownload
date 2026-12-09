// 移植自 musicdl modules/sources/apple.py 与 utils/appleutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0 许可。
// 仅移植匿名可用链路：抓取前端 developer token + amp-api 目录搜索/歌单，取官方 preview（m4a）。
// 未移植：fpdecrypt/widevine 解密、ALAC/AAC 全曲流、媒体库（media-user-token）与歌词标签写入。
// 完整音质需 DRM/账号，Rust 版不提供。

use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, bail, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::OnceCell;
use regex::Regex;
use serde_json::Value;

const SOURCE: &str = "AppleMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/137.0.0.0 Safari/537.36";
const HOME: &str = "https://music.apple.com";
const AMP_API: &str = "https://amp-api.music.apple.com";
const LANGUAGE: &str = "en-US";
const STOREFRONT: &str = "us";

static TOKEN: OnceCell<String> = OnceCell::new();

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

fn api_headers(token: &str) -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Accept", "*/*"),
        ("Accept-Language", LANGUAGE),
        ("Origin", HOME),
        ("Referer", "https://music.apple.com/"),
        ("Authorization", &format!("Bearer {}", token)),
    ])
}

/// 从 Apple Music 首页 index.js 中抓取前端 developer token（与 Python 实现一致）。
async fn developer_token() -> Result<String> {
    if let Some(token) = TOKEN.get() {
        return Ok(token.clone());
    }
    let h = http::headers(&[("User-Agent", UA), ("Accept-Language", LANGUAGE)]);
    let home = http::get_text(&format!("{}/us/browse?l={}", HOME, LANGUAGE), &h).await?;
    let re_js = Regex::new(r#"/assets/index[~-][^/"]+\.js"#)?;
    let js_path = re_js
        .find(&home)
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("Apple Music 首页未找到 index.js"))?;
    let js = http::get_text(&format!("{}{}?l={}", HOME, js_path, LANGUAGE), &h).await?;
    let re_token = Regex::new(r#""(eyJ[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+)""#)?;
    let token = re_token
        .captures(&js)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("Apple Music 前端 token 解析失败"))?;
    let _ = TOKEN.set(token.clone());
    Ok(token)
}

fn cover_of(attrs: &Value) -> Option<String> {
    let raw = attrs.pointer("/artwork/url").and_then(|v| v.as_str())?;
    if !raw.starts_with("http") {
        return None;
    }
    let url = raw
        .replace("{w}", "600")
        .replace("{h}", "600")
        .replace("{f}", "jpg")
        .replace("{c}", "bb");
    Some(url)
}

/// 由 amp-api 的 song 对象构造 Song；preview 不可用时直接丢弃。
async fn build_song(item: &Value) -> Result<Song> {
    let id = str_field(item, &["id"]);
    if id.is_empty() {
        bail!("缺少歌曲 ID");
    }
    let attrs = item
        .get("attributes")
        .ok_or_else(|| anyhow!("缺少 attributes"))?;
    let name = legalize(attrs.get("name").and_then(|v| v.as_str()));
    if name.is_empty() {
        bail!("歌曲名为空");
    }
    let preview = attrs
        .pointer("/previews/0/url")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !preview.starts_with("http") {
        bail!("无 preview 地址");
    }

    let mut song = Song::new(SOURCE);
    song.identifier = id;
    song.song_name = name;
    song.singers = legalize(attrs.get("artistName").and_then(|v| v.as_str()));
    song.album = legalize(attrs.get("albumName").and_then(|v| v.as_str()));
    song.cover_url = cover_of(attrs);
    let duration_s = i64_field(attrs, &["durationInMillis"]).max(0) as u64 / 1000;
    song.duration_s = duration_s;
    song.duration = hms(duration_s);

    let headers = dl_headers();
    let probe = http::probe(preview, &headers).await;
    if !probe.ok || probe.ext.is_empty() {
        bail!("preview 不可用: {}", probe.reason);
    }
    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.headers = headers;
    Ok(song)
}

async fn build_many(items: Vec<Value>, max: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = items.into_iter().take(max).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(4)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    songs.into_iter().map(|(_, s)| s).collect()
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let token = developer_token().await?;
    let headers = api_headers(&token);

    let mut query = crate::http::Qs::new();
    query.append_pair("term", keyword);
    query.append_pair("types", "songs");
    query.append_pair("limit", &limit.to_string());
    query.append_pair("offset", "0");
    query.append_pair("l", LANGUAGE);
    let url = format!(
        "{}/v1/catalog/{}/search?{}",
        AMP_API,
        STOREFRONT,
        query.finish()
    );
    let resp = http::get_json(&url, &headers).await?;
    let items = resp
        .pointer("/results/songs/data")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(build_many(items, limit).await)
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_lowercase();
    if !host.ends_with("music.apple.com") {
        return None;
    }
    let last = parsed
        .path_segments()?
        .last()?
        .trim_end_matches(".html")
        .trim_end_matches(".htm");
    if last.is_empty() {
        None
    } else {
        Some(last.to_string())
    }
}

/// 仅支持 Apple Music 目录歌单（catalog），媒体库歌单需要账号 token。
pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let pid = playlist_id(url).ok_or_else(|| anyhow!("无法解析 Apple Music 歌单 ID: {}", url))?;
    let token = developer_token().await?;
    let headers = api_headers(&token);
    let max = ctx.limit.saturating_mul(10).max(ctx.limit);

    let mut tracks: Vec<Value> = Vec::new();
    let mut offset = 0usize;
    while tracks.len() < max && offset < 1000 {
        let api = format!(
            "{}/v1/catalog/{}/playlists/{}/tracks?limit=100&offset={}&l={}",
            AMP_API, STOREFRONT, pid, offset, LANGUAGE
        );
        let resp = match http::get_json(&api, &headers).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let data = resp
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if data.is_empty() {
            break;
        }
        let got = data.len();
        for item in data {
            let kind = str_field(&item, &["type"]);
            if kind.is_empty() || kind == "songs" {
                tracks.push(item);
            }
        }
        offset += got;
        if got < 100 {
            break;
        }
    }
    Ok(build_many(tracks, max).await)
}
