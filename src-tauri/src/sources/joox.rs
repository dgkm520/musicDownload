// 移植自 musicdl/modules/sources/joox.py（Joox 音源）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// musicdl 采用 PolyForm Noncommercial 1.0.0 许可，仅限非商业用途。
// 说明：代码按匿名路径实现。openjoox2 详情接口（secret=md5(SALT+query)）在无登录
// cookie 时也能拿到 play_url_list，故优先官方地址；官方失败再退 gdstudio 第三方接口
//（该域名常不可达，失败即丢弃该首）。
use crate::http;
use crate::song::Song;
use crate::sources::{field, i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize, now_secs};
use anyhow::{anyhow, Result};
use base64::Engine;
use futures_util::stream::{self, StreamExt};
use md5::{Digest, Md5};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

const SOURCE: &str = "JooxMusicClient";
const SALT: &str = "Jo0x@t3Nc3nT";
const DEFAULT_UID: &str = "142420656";
const DEFAULT_USK: &str = "2a5d97d05dc8fe238150184eaf3519ad";
const GD_HOSTS: [&str; 2] = ["music.gdstudio.xyz", "music.gdstudio.org"];
const GD_VERSION: &str = "2026.08.01";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/149.0.0.0 Safari/537.36";

static NEXT_DATA_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?is)<script[^>]*id="__NEXT_DATA__"[^>]*>([\s\S]*?)</script>"#).unwrap()
});
static TIME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(?:(\d{1,2}):)?(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Accept", "application/json, text/plain, */*"),
        ("Origin", "https://www.joox.com"),
        ("Referer", "https://www.joox.com/"),
        ("x-forwarded-for", "36.73.34.109"),
    ])
}

fn download_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("x-forwarded-for", "36.73.34.109")])
}

/// 等价 Python quote(value, safe="!*'()")。
fn quote_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let ch = byte as char;
        if ch.is_ascii_alphanumeric()
            || matches!(ch, '_' | '.' | '-' | '~' | '!' | '*' | '\'' | '(' | ')')
        {
            out.push(ch);
        } else {
            out.push_str(&format!("%{:02X}", byte));
        }
    }
    out
}

fn md5_hex(text: &str) -> String {
    let digest = Md5::digest(text.as_bytes());
    hex::encode(digest.as_slice())
}

/// secret = md5(SALT + 按插入序拼接的参数)，参数里包含 id。
fn make_secret(song_id: &str) -> String {
    let query = format!(
        "country={}&lang={}&lyric=1&fs=1&im=0&uid={}&usk={}&id={}",
        quote_value("hk"),
        quote_value("zh_TW"),
        quote_value(DEFAULT_UID),
        quote_value(DEFAULT_USK),
        quote_value(song_id)
    );
    md5_hex(&format!("{}{}", SALT, query))
}

/// 拉取单曲详情（含 play_url_list、歌词、封面）。
async fn fetch_meta(song_id: &str) -> Value {
    let path_id = song_id.replace('/', "_");
    let url = format!(
        "https://cache.api.joox.com/openjoox2/v1/track/{}?country=hk&lang=zh_TW&lyric=1&fs=1&im=0&uid={}&usk={}&secret={}",
        path_id,
        DEFAULT_UID,
        DEFAULT_USK,
        make_secret(song_id)
    );
    match http::get_json(&url, &api_headers()).await {
        Ok(v) => v,
        Err(_) => Value::Null,
    }
}

/// 逐首探测官方播放地址。
async fn pick_official(meta: &Value) -> Option<http::Probe> {
    let mut urls: Vec<String> = Vec::new();
    if let Some(list) = meta.get("play_url_list").and_then(|v| v.as_array()) {
        for item in list {
            if let Some(url) = item.as_str() {
                urls.push(url.replace("&amp;", "&"));
            }
        }
    }
    if let Some(url) = meta.get("refrain_url").and_then(|v| v.as_str()) {
        urls.push(url.replace("&amp;", "&"));
    }
    for url in urls {
        if !url.starts_with("http") {
            continue;
        }
        let probe = http::probe(&url, &download_headers()).await;
        if probe.ok && !probe.ext.is_empty() {
            return Some(probe);
        }
    }
    None
}

fn gd_headers(host: &str) -> http::Headers {
    let origin = format!("https://{}", host);
    let referer = format!("https://{}/", host);
    http::headers(&[
        ("User-Agent", UA),
        ("Origin", origin.as_str()),
        ("Referer", referer.as_str()),
        ("X-Requested-With", "XMLHttpRequest"),
        ("Accept", "application/json, text/javascript, */*; q=0.01"),
        (
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        ),
    ])
}

/// gdstudio 第三方接口取下载地址，签名 s = md5(时间|host|版本|id) 的后 8 位大写。
async fn gdstudio_url(host: &str, song_id: &str) -> Option<String> {
    let base = format!("https://{}", host);
    let headers = gd_headers(host);
    let server_time = match http::get_text(&format!("{}/time", base), &headers).await {
        Ok(text) if !text.trim().is_empty() => text.trim().to_string(),
        _ => now_secs().to_string(),
    };
    let stamp: String = server_time.chars().take(9).collect();
    let material = format!("{}|{}|{}|{}", stamp, host, GD_VERSION, song_id);
    let digest = md5_hex(&material);
    let sign = digest
        .get(digest.len().saturating_sub(8)..)
        .unwrap_or_default()
        .to_uppercase();
    let form = [
        ("types", "url".to_string()),
        ("id", song_id.to_string()),
        ("source", "joox".to_string()),
        ("br", "999".to_string()),
        ("s", sign),
    ];
    let text = http::post_form(&format!("{}/api.php", base), &form, &headers)
        .await
        .ok()?;
    let json = http::parse_json_lenient(&text).ok()?;
    json.get("url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| s.starts_with("http"))
}

async fn pick_gdstudio(song_id: &str) -> Option<http::Probe> {
    for host in GD_HOSTS {
        let url = match gdstudio_url(host, song_id).await {
            Some(url) => url,
            None => continue,
        };
        let probe = http::probe(&url, &download_headers()).await;
        if probe.ok && !probe.ext.is_empty() {
            return Some(probe);
        }
    }
    None
}

fn artist_names(v: &Value) -> String {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn first_image(v: &Value) -> Option<String> {
    v.as_array()?
        .first()?
        .get("url")?
        .as_str()
        .map(|s| s.to_string())
        .filter(|s| s.starts_with("http"))
}

/// 清理 LRC：去掉空行与纯时间戳行。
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

fn lrc_duration(lrc: &str) -> u64 {
    let mut max = 0u64;
    for caps in TIME_RE.captures_iter(lrc) {
        let hour = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<u64>().ok())
            .unwrap_or(0);
        let min = caps
            .get(2)
            .and_then(|m| m.as_str().parse::<u64>().ok())
            .unwrap_or(0);
        let sec = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<u64>().ok())
            .unwrap_or(0);
        let total = hour * 3600 + min * 60 + sec;
        if total > max {
            max = total;
        }
    }
    max
}

async fn build_song(item: &Value) -> Result<Song> {
    let song_id = str_field(item, &["id"]);
    if song_id.is_empty() {
        return Err(anyhow!("Joox 结果缺少 id"));
    }
    let meta = fetch_meta(&song_id).await;
    let probe = match pick_official(&meta).await {
        Some(probe) => probe,
        None => pick_gdstudio(&song_id)
            .await
            .ok_or_else(|| anyhow!("Joox 音频地址不可用（官方与第三方均失败）"))?,
    };

    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();

    let mut name = str_field(&meta, &["name"]);
    if name.is_empty() {
        name = str_field(item, &["name"]);
    }
    song.song_name = legalize(Some(name.as_str()));
    if song.song_name.is_empty() {
        return Err(anyhow!("Joox 歌曲名为空"));
    }

    let mut singer = artist_names(
        &field(&meta, &["artist_list"])
            .cloned()
            .unwrap_or(Value::Null),
    );
    if singer.is_empty() {
        singer = artist_names(
            &field(item, &["artist_list"])
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    song.singers = legalize(Some(singer.as_str()));

    let mut album = str_field(&meta, &["album_name"]);
    if album.is_empty() {
        album = str_field(item, &["album_name"]);
    }
    song.album = legalize(Some(album.as_str()));

    song.cover_url = field(&meta, &["images"])
        .and_then(first_image)
        .or_else(|| field(item, &["images"]).and_then(first_image));

    let mut duration = i64_field(item, &["play_duration"]).max(0) as u64;
    if duration == 0 {
        duration = i64_field(&meta, &["play_duration"]).max(0) as u64;
    }
    song.lyric = decode_lrc(&str_field(&meta, &["lrc_content"]));
    if duration == 0 {
        duration = song.lyric.as_deref().map(lrc_duration).unwrap_or(0);
    }
    song.duration_s = duration;
    song.duration = hms(duration);

    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.headers = download_headers();
    Ok(song)
}

/// lrc_content 是 base64 编码的 LRC 文本。
fn decode_lrc(encoded: &str) -> Option<String> {
    if encoded.trim().is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    clean_lrc(&text)
}

/// 搜索结果里 tracks 的元素可能是单元素数组，需要摊平。
fn flatten_track(item: Value) -> Value {
    match item {
        Value::Array(mut arr) if !arr.is_empty() => arr.remove(0),
        other => other,
    }
}

/// 搜索 Joox，返回已带可下载地址的歌曲。
pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let size = ctx.limit.clamp(1, 100);
    let mut query = crate::http::Qs::new();
    query.append_pair("country", "hk");
    query.append_pair("lang", "zh_TW");
    query.append_pair("key", keyword);
    query.append_pair("type", "0");
    let url = format!(
        "https://cache.api.joox.com/openjoox/v2/search_type?{}",
        query.finish()
    );
    let resp = http::get_json(&url, &api_headers()).await?;
    let list = resp
        .get("tracks")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let items: Vec<(usize, Value)> = list
        .into_iter()
        .take(size)
        .map(flatten_track)
        .enumerate()
        .collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(items)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).take(size).collect())
}

/// 解析 Joox 歌单：曲目内嵌在页面的 __NEXT_DATA__ JSON 中。
pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let html = http::get_text(url, &api_headers()).await?;
    let raw = NEXT_DATA_RE
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("Joox 歌单页未找到 __NEXT_DATA__: {url}"))?;
    let data = http::parse_json_lenient(&raw)?;
    let page_props = data
        .get("props")
        .and_then(|v| v.get("pageProps"))
        .ok_or_else(|| anyhow!("Joox 歌单数据结构异常: {url}"))?;
    let tracks = page_props
        .get("allPlaylistTracks")
        .and_then(|v| v.get("tracks"))
        .and_then(|v| v.get("items"))
        .and_then(|v| v.as_array())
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
