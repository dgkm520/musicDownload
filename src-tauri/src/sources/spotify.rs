// 移植自 musicdl modules/sources/spotify.py 与 utils/spotifyutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0 许可。
// 匿名可用部分：网页会话 + TOTP 换取 accessToken / clientToken，走 pathfinder searchDesktop 搜索，
// 只取返回里的 mp3 preview（p.scdn.co）。歌单解析（fetchPlaylist persisted query）未移植。
// 未移植：spotube/spotisaver 等第三方整曲通道、Widevine 解密；完整音质需 DRM/账号，Rust 版不提供。

use crate::http;
use crate::song::Song;
use crate::sources::{str_field, Ctx};
use crate::util::{byte2mb, hms, legalize, now_secs};
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

const SOURCE: &str = "SpotifyMusicClient";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36";
const SEC_CH_UA: &str = r#""Chromium";v="145", "Not(A:Brand";v="24", "Google Chrome";v="145""#;
const PATHFINDER: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
const SEARCH_HASH: &str = "fcad5a3e0d5af727fb76966f06971c19cfa2275e6ff7671196753e008611873c";
const TOTP_VERSION: u32 = 61;
const TOTP_SECRET: [u8; 26] = [
    44, 55, 47, 42, 70, 40, 34, 114, 76, 74, 50, 111, 120, 97, 75, 76, 94, 102, 43, 69, 49, 120,
    118, 80, 64, 78,
];

fn common_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Sec-Ch-Ua", SEC_CH_UA),
        ("Accept", "*/*"),
        ("Accept-Language", "en-US,en;q=0.9"),
        ("Referer", "https://open.spotify.com/"),
        ("Origin", "https://open.spotify.com"),
    ])
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 64;
    let mut block_key = if key.len() > BLOCK {
        Sha1::digest(key).to_vec()
    } else {
        key.to_vec()
    };
    block_key.resize(BLOCK, 0);
    let mut inner_pad = vec![0x36u8; BLOCK];
    let mut outer_pad = vec![0x5cu8; BLOCK];
    for idx in 0..BLOCK {
        inner_pad[idx] ^= block_key[idx];
        outer_pad[idx] ^= block_key[idx];
    }
    let mut inner = Sha1::new();
    inner.update(&inner_pad);
    inner.update(message);
    let inner_digest = inner.finalize();
    let mut outer = Sha1::new();
    outer.update(&outer_pad);
    outer.update(&inner_digest[..]);
    outer.finalize().to_vec()
}

/// 复刻 generatetotp：密钥是把置换后的数字串当 ASCII 字节使用，消息是 16 位十六进制时间步。
fn generate_totp() -> Result<String> {
    let digits: String = TOTP_SECRET
        .iter()
        .enumerate()
        .map(|(idx, value)| (u32::from(*value) ^ (((idx as u32) % 33) + 9)).to_string())
        .collect();
    let step = now_secs() / 30;
    let message = hex::decode(format!("{:016x}", step))?;
    let digest = hmac_sha1(digits.as_bytes(), &message);
    if digest.len() < 20 {
        bail!("TOTP 摘要长度异常");
    }
    let offset = usize::from(digest[19] & 0x0f);
    let code = u32::from_be_bytes([
        digest[offset],
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]) & 0x7fff_ffff;
    Ok(format!("{:06}", code % 1_000_000))
}

async fn session_data() -> Result<(String, String)> {
    let resp = http::get("https://open.spotify.com", &common_headers()).await?;
    let device_id = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|text| {
            Regex::new(r"sp_t=([^;]+)")
                .ok()?
                .captures(text)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string())
        })
        .unwrap_or_default();
    let html = resp.text().await?;

    let mut client_version = Regex::new(r#""clientVersion":"([^"]+)""#)?
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default();
    if client_version.is_empty() {
        let encoded = Regex::new(r#"<script id="appServerConfig" type="text/plain">([^<]+)</script>"#)?
            .captures(&html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().trim().to_string());
        if let Some(encoded) = encoded {
            if let Ok(bytes) = STANDARD.decode(encoded) {
                if let Ok(text) = String::from_utf8(bytes) {
                    if let Ok(config) = serde_json::from_str::<Value>(&text) {
                        client_version = str_field(&config, &["clientVersion"]);
                    }
                }
            }
        }
    }
    if client_version.is_empty() {
        bail!("未能解析 Spotify 客户端版本号");
    }
    Ok((device_id, client_version))
}

async fn access_token(totp: &str, device_id: &str) -> Result<(String, String)> {
    let url = format!(
        "https://open.spotify.com/api/token?reason=init&productType=web-player&totp={}&totpVer={}&totpServer={}",
        totp, TOTP_VERSION, totp
    );
    let cookie = format!("sp_t={}", device_id);
    let headers = if device_id.is_empty() {
        common_headers()
    } else {
        http::headers(&[
            ("User-Agent", UA),
            ("Sec-Ch-Ua", SEC_CH_UA),
            ("Accept", "*/*"),
            ("Accept-Language", "en-US,en;q=0.9"),
            ("Referer", "https://open.spotify.com/"),
            ("Origin", "https://open.spotify.com"),
            ("Cookie", cookie.as_str()),
        ])
    };
    let resp = http::get_json(&url, &headers).await?;
    let token = str_field(&resp, &["accessToken"]);
    let client_id = str_field(&resp, &["clientId"]);
    if token.is_empty() {
        bail!("Spotify accessToken 获取失败");
    }
    Ok((token, client_id))
}

async fn client_token(version: &str, client_id: &str, device_id: &str) -> Result<String> {
    let body = json!({
        "client_data": {
            "client_version": version,
            "client_id": client_id,
            "js_sdk_data": {
                "device_brand": "unknown",
                "device_model": "unknown",
                "os": "windows",
                "os_version": "NT 10.0",
                "device_id": device_id,
                "device_type": "computer"
            }
        }
    });
    let headers = http::headers(&[
        ("User-Agent", UA),
        ("Sec-Ch-Ua", SEC_CH_UA),
        ("Authority", "clienttoken.spotify.com"),
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("Origin", "https://open.spotify.com"),
        ("Referer", "https://open.spotify.com/"),
    ]);
    let resp = http::post_json("https://clienttoken.spotify.com/v1/clienttoken", &body, &headers).await?;
    let token = str_field(&resp, &["granted_token", "token"]);
    if token.is_empty() {
        bail!("Spotify clientToken 获取失败");
    }
    Ok(token)
}

async fn pathfinder(body: &Value, token: &str, ctoken: &str, version: &str) -> Result<Value> {
    let auth = format!("Bearer {}", token);
    let headers = http::headers(&[
        ("User-Agent", UA),
        ("Sec-Ch-Ua", SEC_CH_UA),
        ("Accept", "application/json"),
        ("Content-Type", "application/json;charset=UTF-8"),
        ("Origin", "https://open.spotify.com"),
        ("Referer", "https://open.spotify.com/"),
        ("Authorization", auth.as_str()),
        ("Client-Token", ctoken),
        ("Spotify-App-Version", version),
    ]);
    http::post_json(PATHFINDER, body, &headers).await
}

fn artists_of(track: &Value) -> String {
    let names: Vec<String> = track
        .pointer("/artists/items")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.pointer("/profile/name").and_then(|v| v.as_str()))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();
    legalize(Some(&names.join(", ")))
}

async fn build_song(item: &Value, dl: &http::Headers) -> Result<Song> {
    let data = item.get("item").and_then(|v| v.get("data")).unwrap_or(item);
    let mut song_id = str_field(data, &["id"]);
    if song_id.is_empty() {
        let uri = str_field(data, &["uri"]);
        song_id = uri.trim_start_matches("spotify:track:").to_string();
    }
    if song_id.is_empty() {
        bail!("缺少歌曲 ID");
    }
    let name = legalize(data.get("name").and_then(|v| v.as_str()));
    if name.is_empty() {
        bail!("歌曲名为空");
    }
    let preview = data
        .pointer("/previews/audioPreviews/items/0/url")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !preview.starts_with("http") {
        bail!("无 preview 地址");
    }

    let mut song = Song::new(SOURCE);
    song.identifier = song_id;
    song.song_name = name;
    song.singers = artists_of(data);
    song.album = legalize(data.pointer("/albumOfTrack/name").and_then(|v| v.as_str()));
    song.cover_url = data
        .pointer("/albumOfTrack/coverArt/sources/0/url")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("http"))
        .map(|s| s.to_string());
    let duration_s = data
        .pointer("/duration/totalMilliseconds")
        .and_then(|v| v.as_i64())
        .map(|ms| (ms.max(0) as u64) / 1000)
        .unwrap_or(0);
    song.duration_s = duration_s;
    song.duration = hms(duration_s);

    let probe = http::probe(preview, dl).await;
    if !probe.ok || probe.ext.is_empty() {
        bail!("preview 不可用: {}", probe.reason);
    }
    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.headers = dl.clone();
    Ok(song)
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let (device_id, version) = session_data().await?;
    let totp = generate_totp()?;
    let (token, client_id) = access_token(&totp, &device_id).await?;
    let ctoken = client_token(&version, &client_id, &device_id).await?;

    let body = json!({
        "variables": {
            "searchTerm": keyword,
            "offset": 0,
            "limit": limit,
            "numberOfTopResults": 5,
            "includeAudiobooks": true,
            "includeArtistHasConcertsField": false,
            "includePreReleases": true,
            "includeAuthors": false
        },
        "operationName": "searchDesktop",
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": SEARCH_HASH}}
    });
    let resp = pathfinder(&body, &token, &ctoken, &version).await?;
    let items = resp
        .pointer("/data/searchV2/tracksV2/items")
        .or_else(|| resp.pointer("/data/searchV2/tracks/items"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let dl = http::headers(&[("User-Agent", UA)]);
    let indexed: Vec<(usize, Value)> = items.into_iter().take(limit).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| {
            let dl = dl.clone();
            async move { build_song(&item, &dl).await.map(|s| (idx, s)) }
        })
        .buffer_unordered(4)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}

/// Python 版的歌单解析依赖 fetchPlaylist persisted query 的 sha256 动态抓取，
/// 且 preview 需要额外客户端令牌，Rust 版暂不提供。
pub async fn parse_playlist(_ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    Err(anyhow!("Spotify 歌单解析未移植: {}", url))
}
