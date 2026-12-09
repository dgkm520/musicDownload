// 移植自 musicdl modules/sources/netease.py 与 modules/utils/neteaseutils.py（原作者 CharlesPikachu，微信公众号：Charles的皮卡丘，
// 许可 PolyForm Noncommercial 1.0.0）。未移植：eapi/AES-128-ECB 加密的 player/url/v1 音质优选、weapi(AES-128-CBC+RSA encSecKey)
// 签名、以及 musicdl 中十余个第三方解析站（需 svip 账号或不稳定）。为绕开加密，改用匿名可用的明文接口：
// cloudsearch 搜索、song/enhance/player/url 取地址、song/media/outer/url 兜底、v3/song/detail、v6/playlist/detail、song/lyric。
use crate::http;
use crate::song::Song;
use crate::sources::{field, i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use serde_json::Value;

const SOURCE: &str = "NeteaseMusicClient";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const REFERER: &str = "https://music.163.com/";

fn headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Referer", REFERER)])
}

/// 歌手名拼接（搜索/详情均用 ar 或 artists 数组）。
fn join_singers(item: &Value) -> String {
    for key in ["ar", "artists"] {
        if let Some(arr) = item.get(key).and_then(|v| v.as_array()) {
            let names: Vec<String> = arr
                .iter()
                .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !names.is_empty() {
                return names.join(", ");
            }
        }
    }
    String::new()
}

/// 专辑名与封面（al 或 album 对象）。
fn album_of(item: &Value) -> (String, Option<String>) {
    let album = field(item, &["al", "album"]);
    let name = album
        .and_then(|a| a.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let cover = album
        .and_then(|a| field(a, &["picUrl", "coverUrl", "img1v1Url"]))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("http"));
    (name, cover)
}

/// dt 为毫秒，个别接口给秒，按量级判断。
fn duration_of(item: &Value) -> u64 {
    let raw = i64_field(item, &["dt", "duration"]).max(0) as u64;
    if raw >= 10_000 {
        raw / 1000
    } else {
        raw
    }
}

struct Audio {
    url: String,
    ext: String,
    size: u64,
    bitrate: Option<u32>,
    codec: Option<String>,
}

/// 解析可下载地址：先走明文播放地址接口，失败再用外链兜底（付费曲目会 302 到 /404）。
async fn resolve_audio(song_id: &str) -> Option<Audio> {
    let h = headers();
    let mut candidates: Vec<(String, Option<u32>, Option<String>)> = Vec::new();

    let api = {
        let mut query = crate::http::Qs::new();
        query.append_pair("ids", &format!("[{}]", song_id));
        query.append_pair("br", "320000");
        format!(
            "https://music.163.com/api/song/enhance/player/url?{}",
            query.finish()
        )
    };
    if let Ok(resp) = http::get_json(&api, &h).await {
        if let Some(first) = resp
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|a| a.first())
        {
            let url = str_field(first, &["url"]);
            let br = i64_field(first, &["br"]).max(0) as u32;
            let codec = str_field(first, &["type"]);
            if url.starts_with("http") {
                candidates.push((
                    url,
                    if br > 0 { Some(br) } else { None },
                    if codec.is_empty() { None } else { Some(codec) },
                ));
            }
        }
    }

    candidates.push((
        format!(
            "https://music.163.com/song/media/outer/url?id={}.mp3",
            song_id
        ),
        None,
        Some("mp3".to_string()),
    ));

    for (url, bitrate, codec) in candidates {
        let probe = http::probe(&url, &h).await;
        if probe.ok && !probe.ext.is_empty() && !probe.final_url.contains("/404") {
            return Some(Audio {
                url: probe.final_url,
                ext: probe.ext,
                size: probe.size,
                bitrate,
                codec,
            });
        }
    }
    None
}

async fn fetch_lyric(song_id: &str) -> Option<String> {
    let api = format!(
        "https://music.163.com/api/song/lyric?id={}&lv=1&kv=0&tv=-1",
        song_id
    );
    let resp = http::get_json(&api, &headers()).await.ok()?;
    let text = resp
        .get("lrc")
        .and_then(|l| l.get("lyric"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if text.is_empty() || text.eq_ignore_ascii_case("null") {
        None
    } else {
        Some(text)
    }
}

async fn build_song(item: &Value) -> Result<Song> {
    let song_id = str_field(item, &["id"]);
    if song_id.is_empty() {
        return Err(anyhow!("缺少歌曲 ID"));
    }
    let name = str_field(item, &["name", "songName"]);
    if name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }
    let audio = resolve_audio(&song_id)
        .await
        .ok_or_else(|| anyhow!("网易云未返回可播放地址"))?;

    let (album, cover) = album_of(item);
    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();
    song.song_name = legalize(Some(&name));
    song.singers = legalize(Some(&join_singers(item)));
    song.album = legalize(Some(&album));
    song.cover_url = cover;
    song.duration_s = duration_of(item);
    song.duration = hms(song.duration_s);
    song.ext = audio.ext;
    song.file_size_bytes = audio.size;
    song.file_size = byte2mb(audio.size);
    song.bitrate = audio.bitrate;
    song.codec = audio.codec;
    song.download_url = audio.url;
    song.headers = headers();
    song.lyric = fetch_lyric(&song_id).await;
    Ok(song)
}

async fn build_all(items: Vec<Value>, limit: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = items.into_iter().take(limit).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    songs.into_iter().map(|(_, s)| s).collect()
}

fn songs_of(resp: &Value) -> Vec<Value> {
    resp.get("result")
        .and_then(|r| r.get("songs"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
}

async fn search_raw(keyword: &str, limit: usize) -> Result<Vec<Value>> {
    let h = headers();
    let form = [
        ("s", keyword.to_string()),
        ("type", "1".to_string()),
        ("limit", limit.to_string()),
        ("offset", "0".to_string()),
    ];
    let text = http::post_form("https://music.163.com/api/cloudsearch/pc", &form, &h).await?;
    let resp = http::parse_json_lenient(&text)?;
    let mut songs = songs_of(&resp);
    if songs.is_empty() {
        // 兼容旧检索接口，签名不变
        if let Ok(text) =
            http::post_form("https://music.163.com/api/search/get/web", &form, &h).await
        {
            if let Ok(resp) = http::parse_json_lenient(&text) {
                songs = songs_of(&resp);
            }
        }
    }
    Ok(songs)
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let items = search_raw(keyword, limit).await?;
    Ok(build_all(items, limit).await)
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (key, value) in parsed.query_pairs() {
        if key == "id" && !value.trim().is_empty() {
            return Some(value.trim().to_string());
        }
    }
    // 形如 music.163.com/#/playlist?id=xxx 的 hash 路由
    if let Some(fragment) = parsed.fragment() {
        if let Some((_, query)) = fragment.split_once('?') {
            for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
                if key == "id" && !value.trim().is_empty() {
                    return Some(value.trim().to_string());
                }
            }
        }
        let last = fragment
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("");
        if last.len() >= 5 && last.chars().all(|c| c.is_ascii_digit()) {
            return Some(last.to_string());
        }
    }
    // music.163.com/playlist/3778678 形式
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    for (idx, seg) in segments.iter().enumerate() {
        if *seg == "playlist" {
            if let Some(next) = segments.get(idx + 1) {
                let id = next.trim_end_matches(".html").trim_end_matches(".htm");
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

async fn fetch_details(ids: &[String]) -> Vec<Value> {
    let payload = Value::Array(
        ids.iter()
            .map(|id| {
                let mut obj = serde_json::Map::new();
                obj.insert("v".to_string(), Value::from(0));
                obj.insert(
                    "id".to_string(),
                    match id.parse::<i64>() {
                        Ok(n) => Value::from(n),
                        Err(_) => Value::from(id.clone()),
                    },
                );
                Value::Object(obj)
            })
            .collect(),
    );
    let api = {
        let mut serializer = crate::http::Qs::new();
        serializer.append_pair("c", &payload.to_string());
        format!(
            "https://music.163.com/api/v3/song/detail?{}",
            serializer.finish()
        )
    };
    match http::get_json(&api, &headers()).await {
        Ok(resp) => resp
            .get("songs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let pid = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析网易云歌单 ID: {url}"))?;
    let h = headers();
    let form = [("id", pid.clone()), ("n", "1000".to_string())];
    let text = http::post_form("https://music.163.com/api/v6/playlist/detail", &form, &h).await?;
    let resp = http::parse_json_lenient(&text)?;
    let playlist = resp.get("playlist");
    let max = ctx.limit.saturating_mul(10).max(ctx.limit);

    let mut ids: Vec<String> = playlist
        .and_then(|p| p.get("trackIds"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.get("id"))
                .map(|id| match id {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .filter(|s| !s.is_empty() && s != "null")
                .collect()
        })
        .unwrap_or_default();

    if ids.is_empty() {
        // 退化：playlist.tracks 首屏（最多 10 首）
        let items = playlist
            .and_then(|p| p.get("tracks"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if items.is_empty() {
            return Err(anyhow!("网易云歌单 {pid} 未返回曲目"));
        }
        return Ok(build_all(items, max).await);
    }

    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    ids.truncate(max);

    let mut items: Vec<Value> = Vec::new();
    for chunk in ids.chunks(100) {
        items.extend(fetch_details(chunk).await);
    }
    Ok(build_all(items, max).await)
}
