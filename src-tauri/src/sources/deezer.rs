// 移植自 musicdl（musicdl/modules/sources/deezer.py 与 utils/deezerutils.py）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// 许可：PolyForm Noncommercial 1.0.0
// 限制：匿名态只能拿到 30 秒 preview（cdns-preview）直链；官方全曲需密钥且为
// BF_CBC_STRIPE 加密流，本移植未实现 Blowfish 解密，故不再请求该接口。

use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use serde_json::Value;
use std::collections::HashSet;

const SOURCE: &str = "DeezerMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

#[derive(Clone)]
struct Auth {
    check_form: String,
    /// 匿名态通常为空：为空即说明拿不到全曲 license，只能取 preview。
    #[allow(dead_code)]
    license_token: String,
}

static AUTH: Lazy<tokio::sync::Mutex<Option<Auth>>> = Lazy::new(|| tokio::sync::Mutex::new(None));

fn web_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://www.deezer.com/login"),
        ("Origin", "https://www.deezer.com"),
        ("X-Requested-With", "XMLHttpRequest"),
        ("Accept", "*/*"),
        ("Accept-Language", "en-US,en;q=0.9"),
        ("DNT", "1"),
    ])
}

fn api_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Accept", "*/*")])
}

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

fn gw_url(method: &str, api_token: &str) -> String {
    let mut query = crate::http::Qs::new();
    query.append_pair("api_version", "1.0");
    query.append_pair("api_token", api_token);
    query.append_pair("input", "3");
    query.append_pair("method", method);
    format!("https://www.deezer.com/ajax/gw-light.php?{}", query.finish())
}

/// 判断 JSON 字段是否为“有内容”（对应 Python 的真值判断）。
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(num)) => num.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(text)) => !text.is_empty() && text != "0",
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

async fn auth() -> Option<Auth> {
    {
        let guard = AUTH.lock().await;
        if let Some(cached) = guard.as_ref() {
            return Some(cached.clone());
        }
    }
    let url = gw_url("deezer.getUserData", "null");
    let body = serde_json::json!({});
    let value = http::post_json(&url, &body, &web_headers()).await.ok()?;
    let results = value.get("results")?;
    let info = Auth {
        check_form: str_field(results, &["checkForm"]),
        license_token: results
            .get("USER")
            .and_then(|u| u.get("OPTIONS"))
            .map(|o| str_field(o, &["license_token"]))
            .unwrap_or_default(),
    };
    if info.check_form.is_empty() && info.license_token.is_empty() {
        // 未拿到可用会话（匿名被拒），不缓存，交由公开接口兜底。
        return None;
    }
    let mut guard = AUTH.lock().await;
    *guard = Some(info.clone());
    Some(info)
}

/// 曲目详情：优先 gw-light（字段更全），失败回落公开接口。
async fn song_detail(song_id: &str, api_token: &str) -> Option<Value> {
    let url = gw_url("song.getData", api_token);
    let body = serde_json::json!({ "SNG_ID": song_id });
    if let Ok(value) = http::post_json(&url, &body, &web_headers()).await {
        if !truthy(value.get("error")) && value.get("results").is_some() {
            return Some(value);
        }
    }
    let fallback = format!("https://api.deezer.com/track/{}", song_id);
    http::get_json(&fallback, &api_headers()).await.ok()
}

fn preview_of(detail: &Value) -> Option<String> {
    let media_preview = detail
        .get("results")
        .and_then(|r| r.get("MEDIA"))
        .and_then(|m| m.as_array())
        .and_then(|a| a.first())
        .map(|m| str_field(m, &["HREF"]))
        .unwrap_or_default();
    let candidate = if media_preview.starts_with("http") {
        media_preview
    } else {
        str_field(detail, &["preview"])
    };
    if candidate.starts_with("http") {
        Some(candidate)
    } else {
        None
    }
}

fn fallback_id(detail: &Value) -> Option<String> {
    let nested = detail
        .get("results")
        .and_then(|r| r.get("FALLBACK"))
        .map(|f| str_field(f, &["SNG_ID", "id"]))
        .unwrap_or_default();
    if !nested.trim().is_empty() {
        return Some(nested);
    }
    let public = detail
        .get("fallback")
        .map(|f| str_field(f, &["sng_id", "id"]))
        .unwrap_or_default();
    if public.trim().is_empty() {
        None
    } else {
        Some(public)
    }
}

async fn build_song(item: &Value, api_token: &str) -> Option<Song> {
    let mut song_id = str_field(item, &["id"]);
    if song_id.trim().is_empty() {
        song_id = str_field(item, &["SNG_ID"]);
    }
    if song_id.trim().is_empty() {
        return None;
    }

    // 详情接口全挂时，退回使用搜索条目自身携带的 preview 字段。
    let mut detail = match song_detail(&song_id, api_token).await {
        Some(value) => value,
        None => item.clone(),
    };
    let mut preview = preview_of(&detail);
    if preview.is_none() {
        // 部分地区曲目会返回 fallback id，按 musicdl 的做法重试一次。
        if let Some(alt) = fallback_id(&detail) {
            if alt != song_id {
                if let Some(alt_detail) = song_detail(&alt, api_token).await {
                    if let Some(alt_preview) = preview_of(&alt_detail) {
                        detail = alt_detail;
                        preview = Some(alt_preview);
                    }
                }
            }
        }
    }
    let preview = preview?;

    let headers = api_headers();
    let probe = http::probe(&preview, &headers).await;
    if !probe.ok || probe.ext.is_empty() || !http::is_audio_ext(&probe.ext) {
        return None;
    }

    let results = detail.get("results").cloned().unwrap_or(Value::Null);
    let title = {
        let gw = str_field(&results, &["SNG_TITLE"]);
        if gw.trim().is_empty() {
            str_field(&detail, &["title"])
        } else {
            gw
        }
    };
    if title.trim().is_empty() {
        return None;
    }
    let singer = {
        let gw = str_field(&results, &["ART_NAME"]);
        if gw.trim().is_empty() {
            detail
                .get("artist")
                .map(|a| str_field(a, &["name"]))
                .unwrap_or_default()
        } else {
            gw
        }
    };
    let album = {
        let gw = str_field(&results, &["ALB_TITLE"]);
        if gw.trim().is_empty() {
            detail
                .get("album")
                .map(|a| str_field(a, &["title"]))
                .unwrap_or_default()
        } else {
            gw
        }
    };
    let cover = {
        let pic = str_field(&results, &["ALB_PICTURE"]);
        if !pic.trim().is_empty() {
            Some(format!(
                "https://e-cdns-images.dzcdn.net/images/cover/{}/1200x1200.jpg",
                pic
            ))
        } else {
            let public_cover = detail
                .get("album")
                .map(|a| str_field(a, &["cover_xl"]))
                .unwrap_or_default();
            if public_cover.starts_with("http") {
                Some(public_cover)
            } else {
                None
            }
        }
    };
    let duration_s = {
        let gw = i64_field(&results, &["DURATION"]);
        let value = if gw > 0 {
            gw
        } else {
            i64_field(&detail, &["duration"])
        };
        value.max(0) as u64
    };

    let mut song = Song::new(SOURCE);
    song.identifier = song_id;
    song.song_name = legalize(Some(&title));
    song.singers = legalize(Some(&singer));
    song.album = legalize(Some(&album));
    song.cover_url = cover;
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

async fn build_many(items: Vec<Value>, api_token: &str, limit: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = items.into_iter().enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { (idx, build_song(&item, api_token).await) })
        .buffer_unordered(5)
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
    let limit_text = limit.to_string();
    let url = api_url(
        "https://api.deezer.com/search/track",
        &[("q", keyword), ("limit", limit_text.as_str()), ("index", "0")],
    );
    let value = http::get_json(&url, &api_headers()).await?;
    if truthy(value.get("error")) {
        return Err(anyhow!(
            "Deezer 搜索失败: {}",
            http::truncate(&value.to_string(), 160)
        ));
    }
    let items = value
        .get("data")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default();
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let token = auth()
        .await
        .map(|info| info.check_form)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "null".to_string());
    Ok(build_many(items, &token, limit).await)
}

fn playlist_host_ok(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_lowercase()))
        .map(|h| h.ends_with("deezer.com"))
        .unwrap_or(false)
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let last = parsed
        .path_segments()?
        .last()?
        .trim_end_matches(".html")
        .trim_end_matches(".htm")
        .to_string();
    if last.is_empty() {
        None
    } else {
        Some(last)
    }
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    if !playlist_host_ok(url) {
        return Ok(Vec::new());
    }
    let playlist_id = playlist_id(url).ok_or_else(|| anyhow!("无法解析 Deezer 歌单 ID: {url}"))?;
    let token = auth()
        .await
        .map(|info| info.check_form)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "null".to_string());
    let max = ctx.limit.max(1).saturating_mul(10);

    let mut tracks: Vec<Value> = Vec::new();
    let gw = gw_url("deezer.pagePlaylist", &token);
    let mut start: i64 = 0;
    for _ in 0..5 {
        if tracks.len() >= max {
            break;
        }
        let body = serde_json::json!({
            "playlist_id": playlist_id.as_str(),
            "start": start,
            "tab": 0,
            "header": true,
            "lang": "de",
            "nb": 500,
        });
        let value = match http::post_json(&gw, &body, &web_headers()).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let page = value
            .get("results")
            .and_then(|r| r.get("SONGS"))
            .and_then(|s| s.get("data"))
            .and_then(|d| d.as_array())
            .cloned()
            .unwrap_or_default();
        if page.is_empty() {
            break;
        }
        let got = page.len();
        tracks.extend(page);
        start += got as i64;
        if got < 500 {
            break;
        }
    }

    if tracks.is_empty() {
        let public = format!("https://api.deezer.com/playlist/{}", playlist_id);
        if let Ok(value) = http::get_json(&public, &api_headers()).await {
            tracks = value
                .get("tracks")
                .and_then(|t| t.get("data"))
                .and_then(|d| d.as_array())
                .cloned()
                .unwrap_or_default();
        }
    }
    if tracks.is_empty() {
        return Ok(Vec::new());
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut unique: Vec<Value> = Vec::new();
    for item in tracks {
        let mut id = str_field(&item, &["SNG_ID"]);
        if id.trim().is_empty() {
            id = str_field(&item, &["id"]);
        }
        if id.trim().is_empty() {
            continue;
        }
        if !seen.insert(id) {
            continue;
        }
        unique.push(item);
        if unique.len() >= max {
            break;
        }
    }
    Ok(build_many(unique, &token, max).await)
}
