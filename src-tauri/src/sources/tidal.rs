// 移植自 musicdl modules/sources/tidal.py 与 utils/tidalutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0 许可。
// TIDAL 在 Python 版也强制要求账号（client_id/secret + OAuth access_token）才能搜索与取流，
// 匿名调用 api.tidal.com/v1 固定 401，故匿名拿不到可下载地址时返回空列表，不做占位数据。
// 未移植：OAuth 设备码登录、DASH/MPD 分片拼接、AES-CTR 整曲解密、widevine、ffmpeg 重封装。

use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::stream::{self, StreamExt};
use rand::RngCore;
use serde_json::Value;

const SOURCE: &str = "TIDALMusicClient";
/// 桌面客户端的公开 client id，可匿名读取曲目元数据，但不足以搜索或取流。
const ANON_TOKEN: &str = "fX2JxdmntZWK0ixT";
const UA_ANDROID: &str = "TIDAL_ANDROID/1039 okhttp/3.14.9";
const COUNTRY: &str = "US";

fn api_headers() -> http::Headers {
    http::headers(&[
        ("X-Tidal-Token", ANON_TOKEN),
        ("User-Agent", UA_ANDROID),
        ("Accept", "application/json"),
        ("Connection", "Keep-Alive"),
    ])
}

fn rand_uuid() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// 尝试取 30 秒 preview / 流地址；匿名通常拿不到，失败返回 None。
async fn resolve_stream(song_id: &str) -> Option<(String, http::Headers, u64)> {
    let url = format!(
        "https://api.tidal.com/v1/tracks/{}/playbackinfopostpaywall?countryCode={}&audioquality=LOW&playbackmode=STREAM&assetpresentation=FULL&sessionId={}&requestId={}&deviceType=BROWSER",
        song_id,
        COUNTRY,
        rand_uuid(),
        rand_uuid()
    );
    let resp = http::get_json(&url, &api_headers()).await.ok()?;
    let mime = str_field(&resp, &["manifestMimeType"]);
    if !mime.contains("vnd.tidal.bt") {
        // DASH/MPD 需要分片下载 + 解密，未移植
        return None;
    }
    let manifest = str_field(&resp, &["manifest"]);
    let bytes = STANDARD.decode(manifest).ok()?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    let first = json
        .get("urls")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .and_then(|v| v.as_str())?
        .to_string();
    if !first.starts_with("http") {
        return None;
    }
    let headers = http::headers(&[("User-Agent", UA_ANDROID)]);
    let probe = http::probe(&first, &headers).await;
    if !probe.ok || probe.ext.is_empty() {
        return None;
    }
    Some((probe.final_url, headers, probe.size))
}

fn cover_of(track: &Value) -> Option<String> {
    let cover = str_field(track, &["cover", "imageCover"]);
    if cover.is_empty() {
        return None;
    }
    Some(format!(
        "https://resources.tidal.com/images/{}/640x640.jpg",
        cover.replace('-', "/")
    ))
}

async fn build_song(track: &Value) -> Result<Song> {
    let song_id = str_field(track, &["id"]);
    if song_id.is_empty() {
        bail!("缺少歌曲 ID");
    }
    let name = legalize(track.get("title").and_then(|v| v.as_str()));
    if name.is_empty() {
        bail!("歌曲名为空");
    }
    let singers = track
        .get("artists")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(|v| v.as_str()))
                .collect::<Vec<&str>>()
                .join(", ")
        })
        .unwrap_or_default();

    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();
    song.song_name = name;
    song.singers = legalize(Some(&singers));
    song.album = legalize(track.pointer("/album/title").and_then(|v| v.as_str()));
    song.cover_url = cover_of(track);
    let duration_s = i64_field(track, &["duration"]).max(0) as u64;
    song.duration_s = duration_s;
    song.duration = hms(duration_s);

    let (url, headers, size) = resolve_stream(&song_id)
        .await
        .ok_or_else(|| anyhow!("TIDAL 匿名无法取得可用音频（需要账号）"))?;
    song.download_url = url;
    song.ext = "m4a".to_string();
    song.file_size_bytes = size;
    song.file_size = byte2mb(size);
    song.headers = headers;
    Ok(song)
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let mut query = crate::http::Qs::new();
    query.append_pair("query", keyword);
    query.append_pair("types", "TRACKS");
    query.append_pair("limit", &limit.to_string());
    query.append_pair("offset", "0");
    query.append_pair("countryCode", COUNTRY);
    query.append_pair("deviceType", "BROWSER");
    let url = format!("https://api.tidal.com/v1/search?{}", query.finish());

    // 匿名搜索接口固定 401，此处静默降级为空结果。
    let resp = match http::get_json(&url, &api_headers()).await {
        Ok(value) => value,
        Err(_) => return Ok(Vec::new()),
    };
    let items = resp
        .pointer("/tracks/items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let indexed: Vec<(usize, Value)> = items.into_iter().take(limit).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(3)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let parsed = url::Url::parse(url).map_err(|_| anyhow!("歌单链接非法: {}", url))?;
    let pid = parsed
        .path_segments()
        .and_then(|mut seg| seg.next_back())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("无法解析 TIDAL 歌单 ID: {}", url))?;

    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    let api = format!(
        "https://api.tidal.com/v1/playlists/{}/items?offset=0&limit=100&countryCode={}&locale=en_US&deviceType=BROWSER",
        pid, COUNTRY
    );
    let resp = match http::get_json(&api, &api_headers()).await {
        Ok(value) => value,
        Err(_) => return Ok(Vec::new()),
    };
    let items: Vec<Value> = resp
        .get("items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|entry| entry.get("item").cloned())
                .collect()
        })
        .unwrap_or_default();

    let indexed: Vec<(usize, Value)> = items.into_iter().take(max).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(3)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}
