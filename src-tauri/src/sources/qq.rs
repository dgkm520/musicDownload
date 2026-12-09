// 移植自 musicdl modules/sources/qq.py 与 modules/utils/qqutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0。
// 未移植：obtainqimei（RSA + AES 上报换取 QIMEI）、musics.fcg 加密端点的 sign 签名、
//         第三方 VIP 取链接口；qimei36 使用原实现失败时的兜底常量。
// 限制：官方 vkey 在无登录 cookie 时返回空 purl，匿名通常取不到地址，按规则丢弃后可能为空列表。
use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use base64::engine::general_purpose::{STANDARD as B64, STANDARD_NO_PAD as B64_NOPAD, URL_SAFE as B64_URL};
use base64::Engine as _;
use futures_util::stream::{self, StreamExt};
use rand::Rng;
use serde_json::Value;

const SOURCE: &str = "QQMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const ENDPOINT: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const MUSIC_DOMAIN: &str = "https://isure.stream.qqmusic.qq.com/";
/// 对应 qqutils.obtainqimei 异常时的兜底 q36。
const QIMEI36: &str = "6c9d3cd110abca9b16311cee10001e717614";
const UID: &str = "3931641530";
const VERSION_CODE: u32 = 13020508;

/// 官方音质档位，按从高到低依次尝试。
const QUALITIES: &[(&str, &str)] = &[
    ("AI00", ".flac"),
    ("Q000", ".flac"),
    ("Q001", ".flac"),
    ("F000", ".flac"),
    ("O801", ".ogg"),
    ("O800", ".ogg"),
    ("O600", ".ogg"),
    ("O400", ".ogg"),
    ("M800", ".mp3"),
    ("M500", ".mp3"),
    ("C600", ".m4a"),
    ("C400", ".m4a"),
    ("C200", ".m4a"),
];

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://y.qq.com/"),
        ("Origin", "https://y.qq.com"),
    ])
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Referer", "http://y.qq.com")])
}

fn random_guid() -> String {
    const CHARS: &[u8] = b"abcdef1234567890";
    let mut rng = rand::thread_rng();
    (0..32)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}

/// 与 qqutils.randomsearchid 的取值区间保持一致。
fn random_search_id() -> String {
    let mut rng = rand::thread_rng();
    let head: u128 = rng.gen_range(1u128..=20u128) * 18_014_398_509_481_984u128;
    let mid: u128 = rng.gen_range(0u128..=4_194_304u128) * 4_294_967_296u128;
    let tail: u128 = (crate::util::now_secs() as u128 * 1000) % 86_400_000u128;
    (head + mid + tail).to_string()
}

/// 公共参数（对应 buildcommonparams）。
fn comm(ct: &str) -> Value {
    serde_json::json!({
        "cv": VERSION_CODE.to_string(),
        "v": VERSION_CODE.to_string(),
        "QIMEI36": QIMEI36,
        "ct": ct,
        "tmeAppID": "qqmusic",
        "format": "json",
        "inCharset": "utf-8",
        "outCharset": "utf-8",
        "uid": UID,
    })
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    B64.decode(text)
        .or_else(|_| B64_NOPAD.decode(text))
        .or_else(|_| B64_URL.decode(text))
        .ok()
}

/// 搜索：musicu.fcg 的 DoSearchForQQMusicMobile。
async fn search_items(keyword: &str, limit: usize) -> Result<Vec<Value>> {
    let body = serde_json::json!({
        "comm": comm("11"),
        "music.search.SearchCgiService.DoSearchForQQMusicMobile": {
            "module": "music.search.SearchCgiService",
            "method": "DoSearchForQQMusicMobile",
            "param": {
                "searchid": random_search_id(),
                "query": keyword,
                "search_type": 0,
                "num_per_page": limit,
                "page_num": 1,
                "highlight": 1,
                "grp": 1,
            },
        },
    });
    let resp = http::post_json(ENDPOINT, &body, &api_headers()).await?;
    let items = resp
        .get("music.search.SearchCgiService.DoSearchForQQMusicMobile")
        .and_then(|n| n.get("data"))
        .and_then(|d| d.get("body"))
        .and_then(|b| b.get("item_song"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(items)
}

/// 一次请求取回全部档位的 vkey 地址，保留非空且可用的顺序。
async fn vkey_urls(mid: &str) -> Vec<String> {
    let guid = random_guid();
    let mut filenames: Vec<String> = Vec::with_capacity(QUALITIES.len());
    let mut songmids: Vec<&str> = Vec::with_capacity(QUALITIES.len());
    let mut songtypes: Vec<i32> = Vec::with_capacity(QUALITIES.len());
    for (prefix, ext) in QUALITIES {
        filenames.push(format!("{}{}{}{}", prefix, mid, mid, ext));
        songmids.push(mid);
        songtypes.push(0);
    }
    let body = serde_json::json!({
        "comm": comm("19"),
        "music.vkey.GetVkey.UrlGetVkey": {
            "module": "music.vkey.GetVkey",
            "method": "UrlGetVkey",
            "param": {
                "filename": filenames,
                "guid": guid,
                "songmid": songmids,
                "songtype": songtypes,
            },
        },
    });
    let resp = match http::post_json(ENDPOINT, &body, &api_headers()).await {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let list = resp
        .get("music.vkey.GetVkey.UrlGetVkey")
        .and_then(|n| n.get("data"))
        .and_then(|d| d.get("midurlinfo"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut urls = Vec::new();
    for item in list {
        for key in ["purl", "wifiurl"] {
            let purl = str_field(&item, &[key]);
            let purl = purl.trim();
            if purl.is_empty() {
                continue;
            }
            let url = if purl.starts_with("http") {
                purl.to_string()
            } else {
                format!("{}{}", MUSIC_DOMAIN, purl.trim_start_matches('/'))
            };
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    urls
}

/// 歌词：fcg_query_lyric_new.fcg，返回 base64 编码的 LRC。
async fn fetch_lyric(mid: &str) -> Option<String> {
    let mut query = crate::http::Qs::new();
    for (key, value) in [
        ("songmid", mid),
        ("g_tk", "5381"),
        ("loginUin", "0"),
        ("hostUin", "0"),
        ("format", "json"),
        ("inCharset", "utf8"),
        ("outCharset", "utf-8"),
        ("platform", "yqq"),
    ] {
        query.append_pair(key, value);
    }
    let url = format!(
        "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?{}",
        query.finish()
    );
    let h = http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://y.qq.com/portal/player.html"),
    ]);
    let resp = http::get_json(&url, &h).await.ok()?;
    let content = str_field(&resp, &["lyric"]);
    let raw = decode_base64(&content)?;
    let text = String::from_utf8(raw).ok()?;
    let text = crate::util::decode_entities(&text);
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

async fn build_song(item: &Value) -> Result<Song> {
    let mid = str_field(item, &["mid", "songmid"]).trim().to_string();
    if mid.is_empty() {
        return Err(anyhow!("缺少歌曲 mid"));
    }
    let mut song = Song::new(SOURCE);
    song.identifier = mid.clone();

    let name = str_field(item, &["title", "name", "songname"]);
    song.song_name = legalize(Some(&name));
    if song.song_name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }

    let singers = item
        .get("singer")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    song.singers = legalize(Some(&singers));

    let album_node = item.get("album");
    let album = album_node
        .map(|a| str_field(a, &["title", "name", "albumname"]))
        .unwrap_or_default();
    song.album = legalize(Some(&album));

    let album_mid = album_node
        .map(|a| str_field(a, &["mid", "albummid"]))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| str_field(item, &["albummid"]));
    if !album_mid.is_empty() {
        song.cover_url = Some(format!(
            "https://y.gtimg.cn/music/photo_new/T002R800x800M000{}.jpg",
            album_mid
        ));
    }

    song.duration_s = i64_field(item, &["interval", "duration"]).max(0) as u64;
    song.duration = hms(song.duration_s);

    let dl = dl_headers();
    let mut usable = false;
    for url in vkey_urls(&mid).await {
        let probe = http::probe(&url, &dl).await;
        if probe.ok && !probe.ext.is_empty() {
            song.download_url = probe.final_url;
            song.ext = probe.ext;
            song.file_size_bytes = probe.size;
            song.file_size = byte2mb(probe.size);
            usable = true;
            break;
        }
    }
    if !usable {
        return Err(anyhow!("QQ 未取到可下载地址（匿名 vkey 为空）"));
    }
    song.headers = dl;
    song.lyric = fetch_lyric(&mid).await;
    Ok(song)
}

async fn build_all(items: Vec<Value>, max: usize) -> Vec<Song> {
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
    let items = search_items(keyword, limit).await?;
    let mut songs = build_all(items, limit).await;
    songs.truncate(limit);
    Ok(songs)
}

/// 歌单 ID：优先 ?id= / ?disstid=，否则取路径末段并去掉 .html。
fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (key, value) in parsed.query_pairs() {
        if (key == "id" || key == "disstid") && !value.is_empty() {
            return Some(value.to_string());
        }
    }
    let last = parsed
        .path_segments()?
        .filter(|seg| !seg.is_empty())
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
    let id = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析 QQ 歌单 ID: {url}"))?;
    let mut query = crate::http::Qs::new();
    for (key, value) in [
        ("disstid", id.as_str()),
        ("type", "1"),
        ("json", "1"),
        ("utf8", "1"),
        ("onlysong", "0"),
        ("format", "json"),
    ] {
        query.append_pair(key, value);
    }
    let api = format!(
        "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?{}",
        query.finish()
    );
    let referer = format!("https://y.qq.com/n/ryqq/playlist/{}", id);
    let h = http::headers(&[("User-Agent", UA), ("Referer", referer.as_str())]);
    let resp = http::get_json(&api, &h).await?;
    let detail = resp
        .get("cdlist")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .cloned();
    let tracks: Vec<Value> = detail
        .as_ref()
        .and_then(|d| d.get("songlist"))
        .and_then(|v| v.as_array())
        .cloned()
        .or_else(|| {
            detail
                .as_ref()
                .and_then(|d| d.get("list"))
                .and_then(|v| v.as_array())
                .cloned()
        })
        .or_else(|| resp.get("songlist").and_then(|v| v.as_array()).cloned())
        .unwrap_or_default();

    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    Ok(build_all(tracks, max).await)
}
