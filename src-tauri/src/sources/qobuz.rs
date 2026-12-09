// 移植自 musicdl modules/sources/qobuz.py 与 utils/qobuzutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0 许可。
// 匿名可用部分：官方 catalog/search（网页 app_id + md5 签名）与 playlist/get，
// 音频只走 Python 里的第三方代理（anandserver、gdstudio），probe 通过才保留。
// 未移植：官方 file/url 会话（X-User-Auth-Token）、HKDF 派生会话密钥 + AES-CTR 分段解密、
// widevine/账号登录。完整音质需 DRM/账号，Rust 版不提供；代理全部失效时返回空列表。

use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize, now_secs};
use anyhow::{anyhow, bail, Result};
use futures_util::stream::{self, StreamExt};
use md5::{Digest, Md5};
use once_cell::sync::OnceCell;
use regex::Regex;
use serde_json::Value;

const SOURCE: &str = "QobuzMusicClient";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const UA_PROXY: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36";
const API_BASE: &str = "https://www.qobuz.com/api.json/0.2";
const DEFAULT_APP_ID: &str = "712109809";
const DEFAULT_APP_SECRET: &str = "589be88e4538daea11f509d29e4a23b1";
const ANAND_API_KEY: &str = "ak_8e3f1a7c2b5d9e4f0a6c3b8d1e5f2a9c7b4d0e6f";
const GD_VERSION: &str = "2026.08.01";

#[derive(Clone)]
struct AppCred {
    app_id: String,
    secret: String,
}

static CRED: OnceCell<AppCred> = OnceCell::new();

fn md5_hex(text: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

/// 复刻 QobuzMusicClientUtils.getrequestsig：md5(方法名 + 排序后的 k+v + 时间戳 + 密钥)。
fn request_sig(method: &str, args: &[(&str, String)], ts: &str, secret: &str) -> String {
    let mut sorted: Vec<(&str, String)> = args.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let mut raw = String::new();
    for (key, value) in sorted {
        if matches!(key, "app_id" | "request_ts" | "request_sig") {
            continue;
        }
        raw.push_str(key);
        raw.push_str(&value);
    }
    let method = method.trim_matches('/').replace('/', "");
    md5_hex(&format!("{}{}{}{}", method, raw, ts, secret))
}

async fn scrape_cred() -> Option<AppCred> {
    let headers = http::headers(&[("User-Agent", UA)]);
    let html = http::get_text("https://open.qobuz.com/track/1", &headers)
        .await
        .ok()?;
    let re_js = Regex::new(r#"<script[^>]+src="([^"]+/js/main\.js|/resources/[^"]+/js/main\.js)""#).ok()?;
    let path = re_js.captures(&html)?.get(1)?.as_str().to_string();
    let js_url = url::Url::parse("https://open.qobuz.com")
        .ok()?
        .join(&path)
        .ok()?
        .to_string();
    let js = http::get_text(&js_url, &headers).await.ok()?;
    let re_cred = Regex::new(r#"app_id:"(\d{9})",app_secret:"([a-f0-9]{32})""#).ok()?;
    let caps = re_cred.captures(&js)?;
    Some(AppCred {
        app_id: caps.get(1)?.as_str().to_string(),
        secret: caps.get(2)?.as_str().to_string(),
    })
}

async fn app_cred() -> AppCred {
    if let Some(found) = CRED.get() {
        return found.clone();
    }
    let cred = match scrape_cred().await {
        Some(cred) => cred,
        None => AppCred {
            app_id: DEFAULT_APP_ID.to_string(),
            secret: DEFAULT_APP_SECRET.to_string(),
        },
    };
    let _ = CRED.set(cred.clone());
    cred
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA_PROXY)])
}

/// anandserver 代理：直接返回 flac 流地址。
async fn anandserver_audio(song_id: &str) -> Option<(String, http::Headers)> {
    let headers = http::headers(&[
        ("User-Agent", UA_PROXY),
        ("Accept", "audio/flac, audio/*, */*"),
        ("Accept-Encoding", "identity"),
        ("Referer", "https://open.qobuz.com/"),
        ("Origin", "https://open.qobuz.com"),
        ("X-API-Key", ANAND_API_KEY),
        ("api-key", ANAND_API_KEY),
    ]);
    for url in [
        format!("https://qobuz.anandserver.cfd/api/stream/{}?strict_24=1", song_id),
        format!("https://qobuz.anandserver.cfd/api/stream/{}", song_id),
    ] {
        let probe = http::probe(&url, &headers).await;
        if probe.ok && !probe.ext.is_empty() {
            return Some((probe.final_url, headers.clone()));
        }
    }
    None
}

/// 复刻 js 的 encodeURIComponent（保留 -_.!~*'()），再把 5 个字符转义。
fn encode_uri_component(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => out.push(ch),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '*' => out.push_str("%2A"),
            '\'' => out.push_str("%27"),
            '!' => out.push_str("%21"),
            _ => {
                let mut buf = [0u8; 4];
                for byte in ch.encode_utf8(&mut buf).as_bytes() {
                    out.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    out
}

fn normalize_version(version: &str) -> String {
    version
        .split('.')
        .map(|part| {
            if part.len() == 1 {
                format!("0{}", part)
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<String>>()
        .concat()
}

async fn gdstudio_audio(host: &str, song_id: &str) -> Option<(String, http::Headers)> {
    let origin = format!("https://{}", host);
    let referer = format!("https://{}/", host);
    let headers = http::headers(&[
        ("User-Agent", UA_PROXY),
        ("Origin", origin.as_str()),
        ("Referer", referer.as_str()),
        ("X-Requested-With", "XMLHttpRequest"),
        ("Accept", "application/json, text/javascript, */*; q=0.01"),
        (
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        ),
    ]);
    let time_url = format!("https://{}/time", host);
    let server_time = match http::get_text(&time_url, &headers).await {
        Ok(text) if !text.trim().is_empty() => text.trim().to_string(),
        _ => now_secs().to_string(),
    };
    let head: String = server_time.chars().take(9).collect();
    let raw = format!(
        "{}|{}|{}|{}",
        head,
        host,
        normalize_version(GD_VERSION),
        encode_uri_component(song_id)
    );
    let digest = md5_hex(&raw);
    let sign = digest[digest.len().saturating_sub(8)..].to_uppercase();
    let api = format!("https://{}/api.php", host);
    let form = [
        ("types", "url".to_string()),
        ("id", song_id.to_string()),
        ("source", "qobuz".to_string()),
        ("br", "999".to_string()),
        ("s", sign),
    ];
    let text = http::post_form(&api, &form, &headers).await.ok()?;
    let json = http::parse_json_lenient(&text).ok()?;
    let url = str_field(&json, &["url"]);
    if !url.starts_with("http") {
        return None;
    }
    let probe = http::probe(&url, &dl_headers()).await;
    if !probe.ok || probe.ext.is_empty() {
        return None;
    }
    Some((probe.final_url, dl_headers()))
}

async fn resolve_audio(song_id: &str) -> Option<(String, http::Headers)> {
    if let Some(found) = anandserver_audio(song_id).await {
        return Some(found);
    }
    for host in ["music.gdstudio.xyz", "music.gdstudio.org"] {
        if let Some(found) = gdstudio_audio(host, song_id).await {
            return Some(found);
        }
    }
    None
}

async fn build_song(item: &Value) -> Result<Song> {
    let song_id = str_field(item, &["id", "qobuz_id"]);
    if song_id.is_empty() {
        bail!("缺少歌曲 ID");
    }
    let name = legalize(item.get("title").and_then(|v| v.as_str()));
    if name.is_empty() {
        bail!("歌曲名为空");
    }
    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();
    song.song_name = name;
    song.singers = legalize(item.pointer("/performer/name").and_then(|v| v.as_str()));
    song.album = legalize(item.pointer("/album/title").and_then(|v| v.as_str()));
    song.cover_url = item
        .pointer("/album/image/large")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("http"))
        .map(|s| s.to_string());
    let duration_s = i64_field(item, &["duration"]).max(0) as u64;
    song.duration_s = duration_s;
    song.duration = hms(duration_s);

    let (url, headers) = resolve_audio(&song_id)
        .await
        .ok_or_else(|| anyhow!("Qobuz 匿名代理未返回可用音频"))?;
    let probe = http::probe(&url, &headers).await;
    if !probe.ok || probe.ext.is_empty() {
        bail!("Qobuz 地址不可用: {}", probe.reason);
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
    let cred = app_cred().await;
    let ts = now_secs().to_string();
    let args: Vec<(&str, String)> = vec![
        ("query", keyword.to_string()),
        ("offset", "0".to_string()),
        ("limit", limit.to_string()),
    ];
    let sig = request_sig("catalog/search", &args, &ts, &cred.secret);

    let mut query = crate::http::Qs::new();
    for (key, value) in &args {
        query.append_pair(key, value);
    }
    query.append_pair("app_id", &cred.app_id);
    query.append_pair("request_ts", &ts);
    query.append_pair("request_sig", &sig);
    let url = format!("{}/catalog/search?{}", API_BASE, query.finish());

    let headers = http::headers(&[
        ("User-Agent", UA),
        ("Accept", "application/json"),
        ("X-App-Id", cred.app_id.as_str()),
    ]);
    let resp = http::get_json(&url, &headers).await?;
    let items = resp
        .pointer("/tracks/items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(build_many(items, limit).await)
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (key, value) in parsed.query_pairs() {
        if key == "id" && !value.is_empty() {
            return Some(value.to_string());
        }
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

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let pid = playlist_id(url).ok_or_else(|| anyhow!("无法解析 Qobuz 歌单 ID: {}", url))?;
    let cred = app_cred().await;
    let headers = http::headers(&[
        ("User-Agent", UA),
        ("Accept", "application/json"),
        ("X-App-Id", cred.app_id.as_str()),
    ]);
    let max = ctx.limit.saturating_mul(10).max(ctx.limit);

    let mut tracks: Vec<Value> = Vec::new();
    let mut offset = 0usize;
    while tracks.len() < max && offset < 1000 {
        let ts = now_secs().to_string();
        let args: Vec<(&str, String)> = vec![
            ("playlist_id", pid.clone()),
            ("extra", "tracks".to_string()),
            ("offset", offset.to_string()),
            ("limit", "100".to_string()),
        ];
        let sig = request_sig("playlist/get", &args, &ts, &cred.secret);
        let mut query = crate::http::Qs::new();
        for (key, value) in &args {
            query.append_pair(key, value);
        }
        query.append_pair("app_id", &cred.app_id);
        query.append_pair("request_ts", &ts);
        query.append_pair("request_sig", &sig);
        let api = format!("{}/playlist/get?{}", API_BASE, query.finish());
        let resp = match http::get_json(&api, &headers).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let data = resp
            .pointer("/tracks/items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if data.is_empty() {
            break;
        }
        let got = data.len();
        tracks.extend(data);
        offset += got;
        if got < 100 {
            break;
        }
    }
    Ok(build_many(tracks, max).await)
}
