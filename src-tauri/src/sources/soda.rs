// 移植自 musicdl modules/sources/soda.py 与 modules/utils/sodautils.py（原作者 CharlesPikachu，微信公众号：Charles的皮卡丘，
// 许可 PolyForm Noncommercial 1.0.0）。未移植：a_bogus/X-Bogus 签名的 /luna/search/track、需登录态(X-Helios/X-Medusa)的
// VIP 音质 /luna/pc/track_v2、qiuyu520/qqovo 第三方解析（AES-GCM/HMAC），以及 Spade + AES-CTR 的 play_auth 解密。
// 改用未签名接口：/luna/pc/search/all 搜索、/luna/pc/playlist/detail 歌单、music.douyin.com 分享页取直链与歌词；
// 音轨 encrypt=true（需 play_auth 解密）或无地址的曲目直接丢弃。
use crate::http;
use crate::song::Song;
use crate::sources::{field, i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

const SOURCE: &str = "SodaMusicClient";
const UA_PAGE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";
const UA_API: &str = "LunaPC/3.4.0(388267242)";
const IID: &str = "2204957404569386";
const DEVICE_ID: &str = "2204957404565290";

fn api_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA_API),
        ("Content-Type", "application/json; charset=utf-8"),
        ("X-Luna-Background-Type", "foreground"),
        ("X-Luna-Is-Background-Req", "0"),
        ("X-Luna-Is-Local-User", "1"),
    ])
}

fn page_headers() -> http::Headers {
    http::headers(&[
        ("User-Agent", UA_PAGE),
        (
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        ),
    ])
}

/// 音频直链只带客户端 UA，避免 HTML Accept 影响 CDN 内容协商。
fn media_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA_API)])
}

fn num_of(v: &Value, names: &[&str]) -> f64 {
    match field(v, names) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// 分享页内嵌的 _ROUTER_DATA JSON（对齐 Python 的 (_ROUTER_DATA = ({.*?});) 正则）。
fn router_data(html: &str) -> Option<Value> {
    static RE: Lazy<Option<Regex>> =
        Lazy::new(|| Regex::new(r"(?s)_ROUTER_DATA\s*=\s*(\{.*?\});").ok());
    let re = RE.as_ref()?;
    let captured = re.captures(html)?.get(1)?.as_str().to_string();
    http::parse_json_lenient(&captured).ok()
}

/// 搜索/歌单条目统一取 track 实体（歌单里在 entity.track_wrapper.track）。
fn track_of(item: &Value) -> Option<Value> {
    let entity = item.get("entity")?;
    if let Some(track) = entity.get("track") {
        if track.is_object() {
            return Some(track.clone());
        }
    }
    entity
        .get("track_wrapper")
        .and_then(|w| w.get("track"))
        .filter(|t| t.is_object())
        .cloned()
}

fn album_of(track: &Value) -> (String, Option<String>) {
    let album = track.get("album");
    let name = album
        .and_then(|a| a.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let cover = album.and_then(|a| a.get("url_cover")).and_then(|cover| {
        let base = cover.get("urls")?.as_array()?.first()?.as_str()?;
        let uri = cover.get("uri")?.as_str()?;
        Some(format!("{}{}~c5_500x500.jpg", base, uri))
    });
    (name, cover)
}

fn track_bitrate(track: &Value) -> Option<u32> {
    track
        .get("bit_rates")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|b| b.get("br").and_then(|v| v.as_i64()))
                .max()
                .unwrap_or(0)
                .max(0) as u32
        })
        .filter(|br| *br > 0)
}

/// 逐句歌词转 LRC（对齐 SodaTimedLyricsParser.tolrclinelevel 的毫秒写法）。
fn lrc_of_sentences(sentences: &Value) -> Option<String> {
    let arr = sentences.as_array()?;
    let mut out = String::new();
    for sentence in arr {
        let start_ms = sentence
            .get("startMs")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(0) as u64;
        let mut text = String::new();
        if let Some(words) = sentence.get("words").and_then(|v| v.as_array()) {
            for word in words {
                if let Some(t) = word.get("text").and_then(|v| v.as_str()) {
                    text.push_str(t);
                }
            }
        }
        if text.is_empty() {
            text = sentence
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
        if text.trim().is_empty() {
            continue;
        }
        out.push_str(&format!(
            "[{:02}:{:02}.{:03}]{}\n",
            start_ms / 60000,
            (start_ms % 60000) / 1000,
            start_ms % 1000,
            text
        ));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

struct Play {
    url: String,
    ext: String,
    size: u64,
    name: String,
    artist: String,
    cover: Option<String>,
    duration_s: u64,
    lyric: Option<String>,
}

/// 用分享页取直链；status_code 非 0、encrypt=true、地址不可用都返回 None。
async fn resolve_play(track_id: &str) -> Option<Play> {
    let url = format!(
        "https://music.douyin.com/qishui/share/track?track_id={}",
        track_id
    );
    let html = http::get_text(&url, &page_headers()).await.ok()?;
    let data = router_data(&html)?;
    let audio = data
        .get("loaderData")?
        .get("track_page")?
        .get("audioWithLyricsOption")?;
    let status = audio
        .get("status_code")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    if status != 0 {
        return None;
    }
    if audio
        .get("encrypt")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        // 加密音轨需 play_auth + AES-CTR 解密，未移植
        return None;
    }
    let raw_url = audio
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .replace("\\u002F", "/");
    if !raw_url.starts_with("http") {
        return None;
    }
    let probe = http::probe(&raw_url, &media_headers()).await;
    if !probe.ok || probe.ext.is_empty() {
        return None;
    }
    let cover = audio
        .get("coverURL")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("http"));
    Some(Play {
        url: probe.final_url,
        ext: probe.ext,
        size: probe.size,
        name: str_field(audio, &["trackName"]),
        artist: str_field(audio, &["artistName"]),
        cover,
        duration_s: num_of(audio, &["duration"]).max(0.0) as u64,
        lyric: audio
            .get("lyrics")
            .and_then(|l| l.get("sentences"))
            .and_then(lrc_of_sentences),
    })
}

async fn build_song(track: &Value) -> Result<Song> {
    let track_id = match field(track, &["id"]) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if track_id.is_empty() {
        return Err(anyhow!("缺少歌曲 ID"));
    }
    let play = resolve_play(&track_id)
        .await
        .ok_or_else(|| anyhow!("汽水音乐未返回可播放地址"))?;

    let (album, album_cover) = album_of(track);
    let name = if play.name.trim().is_empty() {
        str_field(track, &["name"])
    } else {
        play.name.clone()
    };
    if name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }
    let mut singers = play.artist.clone();
    if singers.trim().is_empty() {
        if let Some(arr) = track.get("artists").and_then(|v| v.as_array()) {
            singers = arr
                .iter()
                .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<String>>()
                .join(", ");
        }
    }

    let mut song = Song::new(SOURCE);
    song.identifier = track_id;
    song.song_name = legalize(Some(&name));
    song.singers = legalize(Some(&singers));
    song.album = legalize(Some(&album));
    song.cover_url = play.cover.or(album_cover);
    let ms_duration = i64_field(track, &["duration"]).max(0) as u64;
    song.duration_s = if ms_duration >= 10_000 {
        ms_duration / 1000
    } else if play.duration_s > 0 {
        play.duration_s
    } else {
        ms_duration
    };
    song.duration = hms(song.duration_s);
    song.ext = play.ext;
    song.file_size_bytes = play.size;
    song.file_size = byte2mb(play.size);
    song.bitrate = track_bitrate(track);
    song.lyric = play.lyric;
    song.download_url = play.url;
    song.headers = media_headers();
    Ok(song)
}

async fn build_all(tracks: Vec<Value>, limit: usize) -> Vec<Song> {
    let indexed: Vec<(usize, Value)> = tracks.into_iter().take(limit).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, track)| async move { build_song(&track).await.map(|s| (idx, s)) })
        .buffer_unordered(4)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    songs.into_iter().map(|(_, s)| s).collect()
}

/// 未签名搜索接口，返回 (曲目, 下一页游标, 是否还有更多)。
async fn search_page(
    keyword: &str,
    cursor: &str,
    limit: usize,
) -> Result<(Vec<Value>, String, bool)> {
    let count = limit.to_string();
    let url = {
        let mut query = crate::http::Qs::new();
        query.append_pair("q", keyword);
        query.append_pair("cursor", cursor);
        query.append_pair("count", &count);
        query.append_pair("aid", "386088");
        query.append_pair("device_platform", "web");
        query.append_pair("channel", "pc_web");
        query.append_pair("iid", IID);
        query.append_pair("device_id", DEVICE_ID);
        format!("https://api.qishui.com/luna/pc/search/all?{}", query.finish())
    };
    let resp = http::get_json(&url, &api_headers()).await?;
    let groups = resp
        .get("result_groups")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut tracks = Vec::new();
    let mut next_cursor = String::new();
    let mut has_more = false;
    for group in groups {
        let mut found = false;
        for item in group
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
        {
            if let Some(track) = track_of(&item) {
                tracks.push(track);
                found = true;
            }
        }
        if found {
            next_cursor = str_field(&group, &["next_cursor"]);
            has_more = group
                .get("has_more")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        }
    }
    Ok((tracks, next_cursor, has_more))
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let mut tracks: Vec<Value> = Vec::new();
    let mut cursor = "0".to_string();
    for _ in 0..4 {
        let (batch, next, has_more) = search_page(keyword, &cursor, limit).await?;
        if batch.is_empty() {
            break;
        }
        tracks.extend(batch);
        if tracks.len() >= limit || !has_more || next.is_empty() || next == cursor {
            break;
        }
        cursor = next;
    }
    if tracks.is_empty() {
        return Err(anyhow!("汽水音乐搜索无结果（search/all 未返回曲目）"));
    }
    Ok(build_all(tracks, limit).await)
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (key, value) in parsed.query_pairs() {
        if ["playlist_id", "playlistId", "id"]
            .iter()
            .any(|k| key == *k)
            && !value.trim().is_empty()
        {
            return Some(value.trim().to_string());
        }
    }
    if let Some(fragment) = parsed.fragment() {
        if let Some((_, query)) = fragment.split_once('?') {
            for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
                if key == "playlist_id" && !value.trim().is_empty() {
                    return Some(value.trim().to_string());
                }
            }
        }
    }
    for segment in parsed.path_segments()? {
        let id = segment
            .trim_end_matches(".html")
            .trim_end_matches(".htm")
            .trim();
        if id.len() >= 8 && id.chars().all(|c| c.is_ascii_digit()) {
            return Some(id.to_string());
        }
    }
    None
}

async fn playlist_page(pid: &str, cursor: usize, cnt: usize) -> Result<(Vec<Value>, usize)> {
    let (cursor_text, cnt_text) = (cursor.to_string(), cnt.to_string());
    let url = {
        let mut query = crate::http::Qs::new();
        query.append_pair("playlist_id", pid);
        query.append_pair("cursor", &cursor_text);
        query.append_pair("cnt", &cnt_text);
        query.append_pair("aid", "386088");
        query.append_pair("device_platform", "web");
        query.append_pair("channel", "pc_web");
        format!("https://api.qishui.com/luna/pc/playlist/detail?{}", query.finish())
    };
    let resp = http::get_json(&url, &api_headers()).await?;
    let total = resp
        .get("playlist")
        .and_then(|p| p.get("count_tracks"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0) as usize;
    let tracks = resp
        .get("media_resources")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(track_of)
        .collect();
    Ok((tracks, total))
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let pid = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析汽水音乐歌单 ID: {url}"))?;
    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    let mut tracks: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cursor = 0usize;
    for _ in 0..10 {
        let (batch, total) = playlist_page(&pid, cursor, 20).await?;
        if batch.is_empty() {
            break;
        }
        for track in batch {
            let key = format!(
                "{}",
                field(&track, &["id"])
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            );
            if seen.insert(key) {
                tracks.push(track);
            }
        }
        cursor += 20;
        if total > 0 && tracks.len() >= total {
            break;
        }
        if tracks.len() >= max {
            break;
        }
    }
    if tracks.is_empty() {
        return Err(anyhow!("汽水音乐歌单 {pid} 未返回曲目"));
    }
    Ok(build_all(tracks, max).await)
}
