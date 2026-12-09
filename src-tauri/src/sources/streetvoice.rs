// 移植自 musicdl（musicdl/modules/sources/streetvoice.py）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// 许可：PolyForm Noncommercial 1.0.0
// 说明：移植搜索与歌单解析。官方接口只给 HLS(m3u8)，本实现在同域 CDN 上优先探测
// 直链 mp3（<stem>.mp3，经 probe 校验），不可用时回退 HLS 分片。

use crate::http;
use crate::song::Song;
use crate::sources::{str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::Result;
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

const SOURCE: &str = "StreetVoiceMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/121.0.0.0 Safari/537.36";
/// 站内搜索固定每页 10 条。
const PAGE_SIZE: usize = 10;

static ITEM_MARK: Lazy<Regex> = Lazy::new(|| Regex::new(r#"<li[^>]*class="[^"]*item_box"#).unwrap());
static PLAY_ID: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?s)js-search[\s\S]{0,600}?data-id="(\d+)""#).unwrap());
static SONG_HREF: Lazy<Regex> = Lazy::new(|| Regex::new(r"/songs/(\d+)").unwrap());
static H4_LINK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?s)<h4[^>]*>\s*<a[^>]*>(.*?)</a>"#).unwrap());
static H5_LINK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?s)<h5[^>]*>\s*<a[^>]*>(.*?)</a>"#).unwrap());
static IMG_SRC: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?s)<img[^>]+src="([^"]+)""#).unwrap());
static TAGS: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]*>").unwrap());
static BITRATE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\.(\d{2,3})k").unwrap());

struct Item {
    id: String,
    title: String,
    artist: String,
    cover: Option<String>,
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://www.streetvoice.cn/"),
        ("x-requested-with", "XMLHttpRequest"),
    ])
}

fn dl_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA),
        ("Referer", "https://www.streetvoice.cn/"),
    ])
}

fn strip_tags(raw: &str) -> String {
    legalize(Some(TAGS.replace_all(raw, " ").as_ref()))
}

fn pick_link(re: &Regex, block: &str) -> String {
    re.captures(block)
        .and_then(|c| c.get(1))
        .map(|m| strip_tags(m.as_str()))
        .unwrap_or_default()
}

/// 从搜索结果/歌单 HTML 中提取条目。
fn parse_items(html: &str) -> Vec<Item> {
    let starts: Vec<usize> = ITEM_MARK.find_iter(html).map(|m| m.start()).collect();
    let mut items = Vec::with_capacity(starts.len());
    for (idx, start) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).copied().unwrap_or(html.len());
        let block = &html[*start..end];
        let id = PLAY_ID
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .or_else(|| {
                SONG_HREF
                    .captures(block)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_string())
            });
        let id = match id {
            Some(v) => v,
            None => continue,
        };
        let cover = IMG_SRC
            .captures(block)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .filter(|s| s.starts_with("http"));
        items.push(Item {
            id,
            title: pick_link(&H4_LINK, block),
            artist: pick_link(&H5_LINK, block),
            cover,
        });
    }
    items
}

/// 官方 HLS 地址形如 xxx.mp3.96khls.mp3.m3u8，取倒数第二个后缀作为真实音频扩展名。
fn ext_and_bitrate(file_url: &str) -> (String, Option<u32>) {
    let path = url::Url::parse(file_url)
        .map(|u| u.path().to_string())
        .unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or("").to_string();
    let parts: Vec<&str> = name.split('.').collect();
    let mut ext = String::new();
    if parts.len() >= 3 {
        let cand = parts[parts.len() - 2].to_lowercase();
        if http::is_audio_ext(&cand) {
            ext = cand;
        }
    }
    if ext.is_empty() {
        for part in parts.iter().rev() {
            let cand = part.to_lowercase();
            if http::is_audio_ext(&cand) {
                ext = cand;
                break;
            }
        }
    }
    let bitrate = BITRATE
        .captures(&name)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u32>().ok())
        .filter(|n| *n >= 32 && *n <= 1411);
    (ext, bitrate)
}

async fn fetch_detail(song_id: &str) -> Option<Value> {
    let url = format!(
        "https://www.streetvoice.cn/api/v5/song/{}/?_={}",
        song_id,
        now_millis()
    );
    http::get_json(&url, &api_headers()).await.ok()
}

async fn fetch_hls_file(song_id: &str) -> Option<String> {
    let url = format!("https://www.streetvoice.cn/api/v5/song/{}/hls/file/", song_id);
    let empty: &[(&str, String)] = &[];
    let text = http::post_form(&url, empty, &api_headers()).await.ok()?;
    let value = http::parse_json_lenient(&text).ok()?;
    let file = str_field(&value, &["file"]);
    if file.starts_with("http") {
        Some(file)
    } else {
        None
    }
}

/// 由 HLS 地址推导同域直链 mp3（<stem>.mp3），实测可用且为完整音频。
fn direct_mp3_url(hls_url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(hls_url).ok()?;
    let name = parsed.path_segments()?.last()?.to_string();
    let stem = name.split('.').next().unwrap_or("");
    if stem.is_empty() {
        return None;
    }
    let path = parsed.path().to_string();
    let parent = path.strip_suffix(&name).unwrap_or("");
    parsed.set_path(&format!("{}{}.mp3", parent, stem));
    parsed.set_query(None);
    Some(parsed.to_string())
}

/// 解析可下载地址：优先直链 mp3，其次 HLS 分片列表。
async fn resolve_media(song_id: &str) -> Option<(String, bool, http::Probe)> {
    let hls_url = fetch_hls_file(song_id).await?;
    let headers = dl_headers();
    if let Some(direct) = direct_mp3_url(&hls_url) {
        let probe = http::probe(&direct, &headers).await;
        if probe.ok && http::is_audio_ext(&probe.ext) {
            return Some((direct, false, probe));
        }
    }
    let probe = http::probe(&hls_url, &headers).await;
    if probe.ok && !probe.ext.is_empty() {
        return Some((hls_url, true, probe));
    }
    None
}

fn lyric_of(detail: &Value) -> Option<String> {
    let text = str_field(detail, &["lyrics"]);
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("NULL") {
        None
    } else {
        Some(text.to_string())
    }
}

async fn build_song(
    song_id: &str,
    hint_title: &str,
    hint_artist: &str,
    hint_cover: Option<&str>,
) -> Option<Song> {
    let (media, detail) = tokio::join!(resolve_media(song_id), fetch_detail(song_id));
    let (media_url, is_hls, probe) = media?;
    let detail = detail.unwrap_or(Value::Null);

    let headers = dl_headers();
    let (url_ext, url_bitrate) = ext_and_bitrate(&media_url);
    let ext = if is_hls {
        if url_ext.is_empty() {
            "m4a".to_string()
        } else {
            url_ext
        }
    } else {
        probe.ext.clone()
    };
    if !http::is_audio_ext(&ext) {
        return None;
    }

    let detail_name = str_field(&detail, &["name"]);
    let nickname = detail
        .get("user")
        .and_then(|u| u.get("profile"))
        .map(|p| str_field(p, &["nickname"]))
        .unwrap_or_default();
    let album = detail
        .get("album")
        .map(|a| str_field(a, &["name"]))
        .unwrap_or_default();
    let image = str_field(&detail, &["image"]);
    let duration_s = detail
        .get("length")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .max(0.0) as u64;

    let title = if detail_name.trim().is_empty() {
        hint_title.to_string()
    } else {
        detail_name
    };
    if title.trim().is_empty() {
        return None;
    }
    let singer = if nickname.trim().is_empty() {
        hint_artist.to_string()
    } else {
        nickname
    };

    let mut song = Song::new(SOURCE);
    song.identifier = song_id.to_string();
    song.song_name = legalize(Some(&title));
    song.singers = legalize(Some(&singer));
    song.album = legalize(Some(&album));
    song.cover_url = if image.starts_with("http") {
        Some(image)
    } else {
        hint_cover.map(|s| s.to_string())
    };
    song.duration_s = duration_s;
    song.duration = hms(duration_s);
    song.lyric = lyric_of(&detail);
    song.bitrate = url_bitrate.or_else(|| {
        if duration_s > 0 && probe.size > 0 && !is_hls {
            let estimated = ((probe.size.saturating_mul(8) / duration_s) / 1000) as u32;
            if (32..=1411).contains(&estimated) {
                return Some(estimated);
            }
        }
        None
    });
    song.codec = if ext == "mp3" { Some("mp3".into()) } else { None };
    song.ext = ext;
    song.file_size_bytes = probe.size;
    song.file_size = if is_hls {
        "HLS".to_string()
    } else {
        byte2mb(probe.size)
    };
    song.protocol = if is_hls {
        "HLS".to_string()
    } else {
        crate::song::PROTOCOL_HTTP.to_string()
    };
    song.download_url = probe.final_url.clone();
    song.headers = headers;
    Some(song)
}

fn search_url(keyword: &str, page: usize) -> String {
    let mut query = crate::http::Qs::new();
    query.append_pair("page", &page.to_string());
    query.append_pair("q", keyword);
    query.append_pair("type", "song");
    query.append_pair("_pjax", "#pjax-container");
    format!("https://www.streetvoice.cn/search/?{}", query.finish())
}

async fn build_many(items: Vec<(usize, Item)>, limit: usize) -> Vec<Song> {
    let mut songs: Vec<(usize, Song)> = stream::iter(items)
        .map(|(idx, item)| async move {
            let song = build_song(
                &item.id,
                &item.title,
                &item.artist,
                item.cover.as_deref(),
            )
            .await;
            (idx, song)
        })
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
    let max_pages = ((limit + PAGE_SIZE - 1) / PAGE_SIZE).min(10);
    let mut out: Vec<Song> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for page in 1..=max_pages {
        if out.len() >= limit {
            break;
        }
        let url = search_url(keyword, page);
        let html = match http::get_text(&url, &api_headers()).await {
            Ok(text) => text,
            Err(_) => break,
        };
        let items: Vec<Item> = parse_items(&html)
            .into_iter()
            .filter(|item| seen.insert(item.id.clone()))
            .collect();
        if items.is_empty() {
            break;
        }
        let indexed: Vec<(usize, Item)> = items.into_iter().enumerate().collect();
        let remain = limit - out.len();
        out.extend(build_many(indexed, remain).await);
    }
    out.truncate(limit);
    Ok(out)
}

fn playlist_host_ok(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_lowercase()))
        .map(|h| h.ends_with("streetvoice.cn") || h.ends_with("streetvoice.com"))
        .unwrap_or(false)
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    if !playlist_host_ok(url) {
        return Ok(Vec::new());
    }
    let max = ctx.limit.max(1).saturating_mul(10);
    let mut collected: Vec<Item> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for page in 1..=20 {
        if collected.len() >= max {
            break;
        }
        let page_url = if page == 1 {
            url.to_string()
        } else {
            format!(
                "{}{}page={}",
                url,
                if url.contains('?') { '&' } else { '?' },
                page
            )
        };
        let html = match http::get_text(&page_url, &api_headers()).await {
            Ok(text) => text,
            Err(_) => break,
        };
        let items: Vec<Item> = parse_items(&html)
            .into_iter()
            .filter(|item| seen.insert(item.id.clone()))
            .collect();
        if items.is_empty() {
            break;
        }
        collected.extend(items);
    }
    collected.truncate(max);

    let indexed: Vec<(usize, Item)> = collected.into_iter().enumerate().collect();
    let songs = build_many(indexed, max).await;
    Ok(songs)
}
