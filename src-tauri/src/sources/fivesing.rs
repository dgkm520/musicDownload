// 移植自 musicdl/modules/sources/fivesing.py（5sing 音源）
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘）
// musicdl 采用 PolyForm Noncommercial 1.0.0 许可，仅限非商业用途。
// 搜索走 http://search.5sing.kugou.com/home/json，下载地址取自 mobileapi 的
// getSongUrl（sq/hq/lq），歌词/封面取自 newget 接口。
use crate::http;
use crate::song::Song;
use crate::sources::{field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Value};

const SOURCE: &str = "FiveSingMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36";
const QUALITIES: [&str; 3] = ["sq", "hq", "lq"];

fn api_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Referer", "https://5sing.kugou.com/")])
}

fn download_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

static TAG_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]*>").unwrap());
static TIME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(?:(\d{1,2}):)?(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());
static SONGINFO_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"songinfo="([a-z]+)\$(\d+)""#).unwrap());
static SONGID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"songid="(\d+)""#).unwrap());
static SONGKIND_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"songkind="(\d+)""#).unwrap());
static TITLE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r#"songlist_hits[^>]*>([^<]*)<"#).unwrap());
static SINGER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"class="s_soner"[\s\S]{0,400}?<a[^>]*>([^<]*)<"#).unwrap());

/// 去掉 HTML 标签与实体，等价于 Python 的 legalizestring 精简版。
fn plain(text: &str) -> String {
    legalize(Some(&TAG_RE.replace_all(text, "")))
}

/// 清理 LRC：去掉空行与纯时间戳行。
fn clean_lrc(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = normalized
        .split('\n')
        .map(|raw| {
            raw.trim_matches(|c: char| c == '\u{feff}' || c == '\u{200b}' || c.is_whitespace())
                .to_string()
        })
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

/// 用歌词里最大的时间戳兜底推算时长（秒）。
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

async fn fetch_song_url(song_id: &str, song_type: &str) -> Value {
    let url = format!(
        "http://mobileapi.5sing.kugou.com/song/getSongUrl?songid={}&songtype={}",
        song_id, song_type
    );
    match http::get_json(&url, &api_headers()).await {
        Ok(v) => v.get("data").cloned().unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

async fn fetch_detail(song_id: &str, song_type: &str) -> Value {
    let url = format!(
        "http://mobileapi.5sing.kugou.com/song/newget?songid={}&songtype={}&songfields=&userfields=",
        song_id, song_type
    );
    match http::get_json(&url, &api_headers()).await {
        Ok(v) => v.get("data").cloned().unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

/// 按 sq -> hq -> lq 的顺序挑一个真正可下载的地址。
async fn pick_download(download: &Value) -> Option<http::Probe> {
    let mut candidates: Vec<String> = Vec::new();
    for quality in QUALITIES {
        for key in [format!("{}url", quality), format!("{}url_backup", quality)] {
            let url = str_field(download, &[key.as_str()]);
            if url.starts_with("http") {
                candidates.push(url);
            }
        }
    }
    for url in candidates {
        let probe = http::probe(&url, &download_headers()).await;
        if probe.ok && !probe.ext.is_empty() {
            return Some(probe);
        }
    }
    None
}

async fn build_song(item: &Value) -> Result<Song> {
    let song_id = str_field(item, &["songId", "songid", "ID"]);
    let song_type = str_field(item, &["typeEname", "type", "SK"]);
    if song_id.is_empty() || song_type.is_empty() {
        return Err(anyhow!("5sing 搜索结果缺少 songId 或 typeEname"));
    }
    let detail = fetch_detail(&song_id, &song_type).await;
    let download = fetch_song_url(&song_id, &song_type).await;
    let probe = pick_download(&download)
        .await
        .ok_or_else(|| anyhow!("5sing 音频地址不可用"))?;

    let mut song = Song::new(SOURCE);
    song.identifier = song_id.clone();

    let mut name = str_field(item, &["songName", "SN"]);
    if name.is_empty() {
        name = str_field(&detail, &["SN"]);
    }
    song.song_name = plain(&name);
    if song.song_name.is_empty() {
        return Err(anyhow!("5sing 歌曲名为空"));
    }

    let user = field(&detail, &["user"]).cloned().unwrap_or(Value::Null);
    let mut singer = str_field(item, &["singer"]);
    if singer.is_empty() {
        singer = str_field(&user, &["NN", "nickName"]);
    }
    song.singers = plain(&singer);
    song.album = plain(&str_field(&detail, &["albumName"]));

    let cover = str_field(&user, &["I"]);
    if cover.starts_with("http") {
        song.cover_url = Some(cover);
    }

    let lyric = clean_lrc(&str_field(&detail, &["dynamicWords"]));
    song.duration_s = lyric.as_deref().map(lrc_duration).unwrap_or(0);
    song.duration = hms(song.duration_s);
    song.lyric = lyric;

    song.download_url = probe.final_url;
    song.ext = probe.ext;
    song.file_size_bytes = probe.size;
    song.file_size = byte2mb(probe.size);
    song.headers = download_headers();
    Ok(song)
}

/// 搜索 5sing，返回已带可下载地址的歌曲。
pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let size = ctx.limit.clamp(1, 100);
    let mut query = crate::http::Qs::new();
    query.append_pair("keyword", keyword);
    query.append_pair("sort", "1");
    query.append_pair("page", "1");
    query.append_pair("filter", "0");
    query.append_pair("type", "0");
    let url = format!("http://search.5sing.kugou.com/home/json?{}", query.finish());
    let resp = http::get_json(&url, &api_headers()).await?;
    let list = resp
        .get("list")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let items: Vec<(usize, Value)> = list.into_iter().take(size).enumerate().collect();
    let mut songs: Vec<(usize, Song)> = stream::iter(items)
        .map(|(idx, item)| async move { build_song(&item).await.map(|s| (idx, s)) })
        .buffer_unordered(5)
        .filter_map(|res| async move { res.ok() })
        .collect()
        .await;
    songs.sort_by_key(|(idx, _)| *idx);
    Ok(songs.into_iter().map(|(_, s)| s).take(size).collect())
}

fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let last = parsed.path_segments()?.last()?;
    let id = last.trim_end_matches(".html").trim_end_matches(".htm");
    if id.is_empty() {
        None
    } else {
        Some(id.to_string())
    }
}

/// 解析 5sing 歌单页。页面若已改为前端渲染，HTML 里取不到曲目时返回空列表。
pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let _id = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析 5sing 歌单 ID: {url}"))?;
    let html = http::get_text(url, &api_headers())
        .await
        .unwrap_or_default();

    let mut tracks: Vec<Value> = Vec::new();
    for chunk in html.split("<li") {
        let from_songinfo = SONGINFO_RE.captures(chunk).and_then(|caps| {
            let kind = caps.get(1)?.as_str().to_string();
            let song_id = caps.get(2)?.as_str().to_string();
            Some((kind, song_id))
        });
        let pair = match from_songinfo {
            Some(pair) => pair,
            None => {
                let song_id = SONGID_RE
                    .captures(chunk)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_string());
                let kind = SONGKIND_RE
                    .captures(chunk)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str().to_string())
                    .and_then(|k| match k.as_str() {
                        "1" => Some("yc".to_string()),
                        "2" => Some("fc".to_string()),
                        "3" => Some("bz".to_string()),
                        _ => None,
                    });
                match (song_id, kind) {
                    (Some(song_id), Some(kind)) => (kind, song_id),
                    _ => continue,
                }
            }
        };
        let title = TITLE_RE
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let singer = SINGER_RE
            .captures(chunk)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        tracks.push(json!({
            "songId": pair.1,
            "typeEname": pair.0,
            "songName": title,
            "singer": singer,
        }));
    }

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
