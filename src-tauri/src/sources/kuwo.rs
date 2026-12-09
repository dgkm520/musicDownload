// 移植自 musicdl/modules/sources/kuwo.py 与 utils/kuwoutils.py 的公开接口部分。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），许可协议 PolyForm Noncommercial 1.0.0。
// 本文件仅用于非商业用途，商用请联系原作者授权。
// 未移植：musicdl 的自定义 DES 加密 mobi 接口与多路第三方镜像，改用 anti.s 公开取链 + H5 详情。

use crate::http;
use crate::song::Song;
use crate::sources::{field, i64_field, str_field, Ctx};
use crate::util::{hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use serde_json::Value;

const SOURCE: &str = "KuwoMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

fn headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

/// 酷我搜索接口返回的是单引号“伪 JSON”，先按 JSON 解析，失败再走 json5。
fn parse_search_json(text: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        return Ok(v);
    }
    json5::from_str::<Value>(text.trim()).map_err(|e| anyhow!("解析酷我搜索响应失败: {e}"))
}

fn music_id(item: &Value) -> String {
    str_field(item, &["MUSICRID", "musicrid", "musicId"])
        .trim_start_matches("MUSIC_")
        .to_string()
}

fn cover_of(item: &Value) -> Option<String> {
    field(
        item,
        &[
            "hts_MVPIC",
            "albumpic",
            "pic",
            "MVPIC",
            "web_albumpic_short",
            "web_artistpic_short",
        ],
    )
    .and_then(|v| v.as_str())
    .map(|s| s.trim())
    .filter(|s| s.starts_with("http"))
    .map(|s| s.to_string())
}

fn build_lrc(lrc_list: &Value) -> Option<String> {
    let arr = lrc_list.as_array()?;
    let mut out = String::new();
    for item in arr {
        let line = item.get("lineLyric").and_then(|v| v.as_str()).unwrap_or("");
        let time = item
            .get("time")
            .and_then(|v| v.as_str())
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        if line.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("[{}]{}\n", fmt_time(time), line));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn fmt_time(secs: f64) -> String {
    let mins = (secs / 60.0).floor();
    let rest = secs - mins * 60.0;
    format!("{:02}:{:05.2}", mins as u64, rest)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// 清洗酷我 raw lrc：去掉逐字时间标签与空行。
fn clean_raw_lrc(raw: &str) -> Option<String> {
    let word_tag = regex::Regex::new(r"<(-?\d+),(-?\d+)>").ok()?;
    let mut out = Vec::new();
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if !line.starts_with('[') {
            continue;
        }
        let cleaned = word_tag.replace_all(line, "").to_string();
        let payload = cleaned.splitn(2, ']').nth(1).unwrap_or("").trim();
        if payload.is_empty() {
            continue;
        }
        out.push(cleaned.trim_end().to_string());
    }
    if out.is_empty() {
        None
    } else {
        Some(format!("{}\n", out.join("\n")))
    }
}

/// 酷我加密歌词兜底：params 异或 "yeelion" 后 base64，响应经 zlib + 再异或解出 LRC。
async fn fetch_lyric_fallback(song_id: &str) -> Option<String> {
    use base64::Engine;
    use std::io::Read;

    const KEY: &[u8] = b"yeelion";
    let params = format!(
        "user=12345,web,web,web&requester=localhost&req=1&rid=MUSIC_{}&lrcx=1",
        song_id
    );
    let encrypted: Vec<u8> = params
        .bytes()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    let query = base64::engine::general_purpose::STANDARD.encode(encrypted);
    let url = format!("http://newlyric.kuwo.cn/newlyric.lrc?{}", query);
    let resp = http::get(&url, &headers()).await.ok()?;
    let bytes = resp.bytes().await.ok()?;
    if !bytes.starts_with(b"tp=content") {
        return None;
    }
    let split = find_subslice(&bytes, b"\r\n\r\n")? + 4;
    let mut inflated = Vec::new();
    flate2::read::ZlibDecoder::new(&bytes[split..])
        .read_to_end(&mut inflated)
        .ok()?;
    let b64 = String::from_utf8_lossy(&inflated).to_string();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    let plain: Vec<u8> = decoded
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY[i % KEY.len()])
        .collect();
    let (text, _, _) = encoding_rs::GB18030.decode(&plain);
    clean_raw_lrc(&text)
}

/// 拉取酷我 H5 详情：封面、专辑、时长、歌词。
async fn fetch_detail(song_id: &str) -> Option<(String, String, String, u64, Option<String>)> {
    let url = format!(
        "https://m.kuwo.cn/newh5/singles/songinfoandlrc?musicId={}",
        song_id
    );
    let h = http::headers(&[
        ("User-Agent", UA),
        ("Referer", &format!("https://m.kuwo.cn/yinyue/{}", song_id)),
    ]);
    // 酷我对该接口有随机限流，返回 data=null 时重试几次
    let mut resp = Value::Null;
    for attempt in 0..5u32 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }
        if let Ok(v) = http::get_json(&url, &h).await {
            if v.get("data").map(|d| !d.is_null()).unwrap_or(false) {
                resp = v;
                break;
            }
        }
    }
    let data = resp.get("data")?;
    if data.is_null() {
        return None;
    }
    let info = data.get("songinfo").cloned().unwrap_or(Value::Null);
    let album = str_field(&info, &["album", "albumName"]);
    let pic = str_field(&info, &["pic", "albumpic"]);
    let name = str_field(&info, &["songName", "name"]);
    let duration = i64_field(&info, &["duration"]).max(0) as u64;
    let lyric = data.get("lrclist").or_else(|| data.get("lrcList")).and_then(build_lrc);
    Some((name, album, pic, duration, lyric))
}

async fn resolve_url(song_id: &str) -> Result<String> {
    let url = format!(
        "http://antiserver.kuwo.cn/anti.s?type=convert_url&format=mp3&response=url&rid=MUSIC_{}",
        song_id
    );
    let text = http::get_text(&url, &headers()).await?;
    let url = text.trim().trim_matches('"').to_string();
    if !url.starts_with("http") {
        return Err(anyhow!("酷我未返回可下载地址: {}", http::truncate(&text, 60)));
    }
    Ok(url)
}

async fn build_song(item: &Value) -> Result<Song> {
    let song_id = music_id(item);
    if song_id.is_empty() {
        return Err(anyhow!("缺少歌曲 ID"));
    }
    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();
    song.song_name = legalize(Some(&str_field(item, &["SONGNAME", "NAME", "name", "songName"])));
    song.singers = legalize(Some(&str_field(item, &["ARTIST", "artist"])));
    song.album = legalize(Some(&str_field(item, &["ALBUM", "album"])));
    song.duration_s = i64_field(item, &["DURATION", "duration"]).max(0) as u64;
    song.cover_url = cover_of(item);

    if let Some((name, album, pic, duration, lyric)) = fetch_detail(&song_id).await {
        if song.song_name.is_empty() && !name.is_empty() {
            song.song_name = legalize(Some(&name));
        }
        if song.album.is_empty() && !album.is_empty() {
            song.album = legalize(Some(&album));
        }
        if !pic.trim().is_empty() {
            song.cover_url = Some(pic);
        }
        if duration > 0 {
            song.duration_s = duration;
        }
        song.lyric = lyric;
    }
    if song.lyric.is_none() {
        song.lyric = fetch_lyric_fallback(&song_id).await;
    }
    if song.song_name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }
    song.duration = hms(song.duration_s);

    let url = resolve_url(&song_id).await?;
    let dl = http::headers(&[("User-Agent", UA), ("Referer", "http://www.kuwo.cn/")]);
    let probe = http::probe(&url, &dl).await;
    if !probe.ok || probe.ext.is_empty() {
        return Err(anyhow!("酷我音频地址不可用: {}", probe.reason));
    }
    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = crate::util::byte2mb(probe.size);
    song.headers = dl;
    Ok(song)
}

pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let rn = ctx.limit.clamp(1, 100);
    let url = {
        let rn_text = rn.to_string();
        let mut query = crate::http::Qs::new();
        for (k, v) in [
            ("all", keyword),
            ("ft", "music"),
            ("itemset", "web_2013"),
            ("client", "kt"),
            ("pn", "0"),
            ("rn", rn_text.as_str()),
            ("rformat", "json"),
            ("encoding", "utf8"),
        ] {
            query.append_pair(k, v);
        }
        format!("http://search.kuwo.cn/r.s?{}", query.finish())
    };
    let text = http::get_text(&url, &headers()).await?;
    let resp = parse_search_json(&text)?;
    let list = resp
        .get("abslist")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let indexed: Vec<(usize, Value)> = list.into_iter().take(rn).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(6)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k == "id" && !v.is_empty() {
            return Some(v.to_string());
        }
    }
    let last = parsed.path_segments()?.last()?.trim_end_matches(".html").trim_end_matches(".htm");
    if last.is_empty() {
        None
    } else {
        Some(last.to_string())
    }
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let pid = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析酷我歌单 ID: {url}"))?;
    let mut tracks: Vec<Value> = Vec::new();
    for page in 1..=20 {
        let api = format!(
            "https://m.kuwo.cn/newh5app/wapi/api/www/playlist/playListInfo?pid={}&pn={}&rn=100",
            pid, page
        );
        let resp = match http::get_json(&api, &headers()).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let list = resp
            .get("data")
            .and_then(|d| d.get("musicList"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if list.is_empty() {
            break;
        }
        let total = resp
            .get("data")
            .and_then(|d| d.get("total"))
            .and_then(|v| v.as_str())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        tracks.extend(list);
        if total > 0 && tracks.len() >= total {
            break;
        }
    }
    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    let indexed: Vec<(usize, Value)> = tracks.into_iter().take(max).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(indexed)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(6)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).collect())
}
