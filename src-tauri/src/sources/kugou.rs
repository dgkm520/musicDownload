// 移植自 musicdl modules/sources/kugou.py 与 modules/utils/kugouutils.py。
// 原作者 CharlesPikachu（微信公众号：Charles的皮卡丘），PolyForm Noncommercial 1.0.0。
// 未移植：设备注册 r_register_dev（AES-CBC + RSA PKCS1 加密）、v5/url 官方取链签名、
//         musics 加密端点与各类第三方 VIP 解析接口；改用匿名可用的 getSongInfo.php
//         与 trackercdn 兜底取链，因此只有免费曲目（pay_type=0）能拿到地址。
use crate::http;
use crate::song::Song;
use crate::sources::{i64_field, str_field, Ctx};
use crate::util::{byte2mb, hms, legalize};
use anyhow::{anyhow, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use futures_util::stream::{self, StreamExt};
use md5::{Digest, Md5};
use serde_json::Value;
use std::collections::HashSet;

const SOURCE: &str = "KugouMusicClient";
const UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
/// 酷狗歌单接口的固定密钥（对应 kugouutils.SIGNATURE_ANDROID_SECRET）。
const PLAYLIST_SECRET: &str = "OIlwieks28dk2k092lksi2UIkp";

fn md5_hex(text: &str) -> String {
    hex::encode(Md5::digest(text.as_bytes()))
}

fn headers() -> http::Headers {
    http::headers(&[("User-Agent", UA)])
}

fn dl_headers() -> http::Headers {
    http::headers(&[("User-Agent", UA), ("Referer", "https://www.kugou.com/")])
}

/// 从 "歌手 - 歌名" 拆出歌手与歌名。
fn split_title(name: &str) -> Option<(String, String)> {
    let idx = name.find(" - ")?;
    let singer = name[..idx].trim();
    let title = name[idx + 3..].trim();
    if singer.is_empty() || title.is_empty() {
        None
    } else {
        Some((singer.to_string(), title.to_string()))
    }
}

/// 取 JSON 里可能是字符串、也可能是字符串数组的地址字段。
fn urls_of(node: &Value, names: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for name in names {
        match node.get(*name) {
            Some(Value::String(s)) => {
                if s.starts_with("http") {
                    out.push(s.clone());
                }
            }
            Some(Value::Array(arr)) => {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        if s.starts_with("http") {
                            out.push(s.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// 单页 web 搜索：返回列表与「本页是否带权限字段」。
async fn fetch_web_page(keyword: &str, limit: usize, page: usize) -> Option<(Vec<Value>, bool)> {
    let mut query = crate::http::Qs::new();
    query.append_pair("format", "json");
    query.append_pair("keyword", keyword);
    query.append_pair("platform", "WebFilter");
    query.append_pair("page", &page.to_string());
    query.append_pair("pagesize", &limit.to_string());
    let api = format!("https://songsearch.kugou.com/song_search_v2?{}", query.finish());
    let resp = http::get_json(&api, &headers()).await.ok()?;
    let list = resp
        .get("data")
        .and_then(|d| d.get("lists"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let has_privilege = list
        .iter()
        .any(|item| item.get("Privilege").or_else(|| item.get("privilege")).is_some());
    Some((list, has_privilege))
}

/// 搜索：web_v2 逐页筛出免费曲目（Privilege<=8），失败时退回移动端 v3 接口。
async fn search_items(keyword: &str, limit: usize) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    let mut web_ok = false;
    for page in 1..=3usize {
        match fetch_web_page(keyword, limit, page).await {
            Some((list, has_privilege)) => {
                if list.is_empty() {
                    break;
                }
                web_ok = true;
                if !has_privilege {
                    out.extend(list);
                    break;
                }
                for item in list {
                    // 酷狗 web 侧 Privilege=10 为付费，<=8 才可能匿名取到地址。
                    if i64_field(&item, &["Privilege", "privilege"]) <= 8 {
                        out.push(item);
                    }
                }
            }
            None => break,
        }
        if out.len() >= limit {
            break;
        }
    }
    if web_ok {
        out.truncate(limit);
        return Ok(out);
    }

    let mut query = crate::http::Qs::new();
    query.append_pair("format", "json");
    query.append_pair("keyword", keyword);
    query.append_pair("page", "1");
    query.append_pair("pagesize", &limit.to_string());
    query.append_pair("showtype", "1");
    let api = format!("http://mobilecdn.kugou.com/api/v3/search/song?{}", query.finish());
    let resp = http::get_json(&api, &headers()).await?;
    Ok(resp
        .get("data")
        .and_then(|d| d.get("info"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default())
}

/// 播放信息：取 url、时长、封面、码率等（付费曲目 url 为空）。
async fn fetch_info(hash: &str) -> Option<Value> {
    if hash.is_empty() {
        return None;
    }
    let mut query = crate::http::Qs::new();
    query.append_pair("cmd", "playInfo");
    query.append_pair("hash", hash);
    let url = format!("https://m.kugou.com/app/i/getSongInfo.php?{}", query.finish());
    http::get_json(&url, &headers()).await.ok()
}

/// 组装候选下载地址：播放信息 → trackercdn v2（下载/播放）→ 旧版 trackercdn。
async fn candidate_urls(hash: &str, info: Option<&Value>) -> Vec<String> {
    if let Some(info) = info {
        let direct = urls_of(info, &["url", "play_url"]);
        if !direct.is_empty() {
            return direct;
        }
        // pay_type 非 0 即付费曲目，tracker 一定拿不到地址，直接放弃。
        if i64_field(info, &["pay_type", "payType"]) > 0 {
            return Vec::new();
        }
    }
    let mut out = Vec::new();
    let key = md5_hex(&format!("{}kgcloudv2", hash));
    let apis = [
        format!(
            "https://trackercdn.kugou.com/i/v2/?cdnBackup=1&behavior=download&pid=1&cmd=21&appid=1001&hash={}&key={}",
            hash, key
        ),
        format!(
            "https://trackercdnbj.kugou.com/i/v2/?cmd=23&pid=1&behavior=play&hash={}&key={}",
            hash, key
        ),
    ];
    for api in apis {
        if let Ok(resp) = http::get_json(&api, &headers()).await {
            out = urls_of(&resp, &["url", "backup_url", "backupUrl", "mp3Url", "backupMp3Url"]);
            if !out.is_empty() {
                return out;
            }
        }
    }
    let old_key = md5_hex(&format!("{}kgcloud", hash));
    let api = format!(
        "https://trackercdn.kugou.com/i/?cmd=4&pid=1&forceDown=0&vip=1&hash={}&key={}",
        hash, old_key
    );
    if let Ok(resp) = http::get_json(&api, &headers()).await {
        out = urls_of(&resp, &["url", "backup_url"]);
    }
    out
}

/// KRC 歌词：先搜索候选，再按 id + accesskey 下载并 base64 解码。
async fn fetch_lyric(hash: &str, keyword: &str, duration_s: u64) -> Option<String> {
    if keyword.is_empty() {
        return None;
    }
    let mut query = crate::http::Qs::new();
    query.append_pair("keyword", keyword);
    query.append_pair("duration", &duration_s.to_string());
    query.append_pair("hash", hash);
    query.append_pair("ver", "1");
    query.append_pair("man", "yes");
    query.append_pair("client", "mobi");
    let url = format!("https://krcs.kugou.com/search?{}", query.finish());
    let resp = http::get_json(&url, &headers()).await.ok()?;
    let candidate = resp.get("candidates")?.as_array()?.first()?;
    let id = str_field(candidate, &["id"]);
    let accesskey = str_field(candidate, &["accesskey"]);
    if id.is_empty() || accesskey.is_empty() {
        return None;
    }
    let url = format!(
        "https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=lrc&charset=utf8",
        id, accesskey
    );
    let resp = http::get_json(&url, &headers()).await.ok()?;
    let content = str_field(&resp, &["content"]);
    if content.is_empty() {
        return None;
    }
    let raw = B64.decode(content.trim()).ok()?;
    let text = String::from_utf8(raw).ok()?;
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// 封面：优先 union_cover / album_img，把 {size} 占位替换为 300。
fn cover_of(item: &Value, info: Option<&Value>) -> Option<String> {
    let mut cover = str_field(item, &["Image", "AlbumImage", "cover"]);
    if cover.is_empty() {
        cover = item
            .get("trans_param")
            .map(|t| str_field(t, &["union_cover"]))
            .unwrap_or_default();
    }
    if cover.is_empty() {
        if let Some(info) = info {
            cover = str_field(info, &["album_img"]);
        }
    }
    let cover = cover.replace("{size}", "300");
    if cover.starts_with("http") {
        Some(cover)
    } else {
        None
    }
}

async fn build_song(item: &Value) -> Result<Song> {
    let hash = str_field(item, &["FileHash", "hash", "HQFileHash", "SQFileHash"])
        .trim()
        .to_string();
    if hash.is_empty() {
        return Err(anyhow!("缺少音频 hash"));
    }
    let info = fetch_info(&hash).await;

    let mut song = Song::new(SOURCE);
    song.identifier = hash.clone();

    let raw_name = str_field(item, &["SongName", "songname", "name", "title"]);
    let file_name = {
        let from_item = str_field(item, &["FileName", "filename"]);
        if from_item.is_empty() {
            info.as_ref().map(|i| str_field(i, &["fileName"])).unwrap_or_default()
        } else {
            from_item
        }
    };

    let mut singers = str_field(item, &["SingerName", "singername", "artist_name"]);
    if singers.is_empty() {
        if let Some(arr) = item
            .get("Singers")
            .or_else(|| item.get("singerinfo"))
            .and_then(|v| v.as_array())
        {
            singers = arr
                .iter()
                .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
        }
    }
    let mut song_name = raw_name.clone();
    if let Some((head_singer, title)) = split_title(&raw_name) {
        if singers.is_empty() {
            singers = head_singer;
            song_name = title;
        } else if singers.contains(head_singer.as_str()) || head_singer.contains(singers.as_str()) {
            // 歌单条目形如 "歌手 - 歌名"，去掉重复的歌手前缀。
            song_name = title;
        }
    }
    if singers.is_empty() {
        if let Some((singer, title)) = split_title(&file_name) {
            singers = singer;
            if song_name.is_empty() {
                song_name = title;
            }
        }
    }
    song.song_name = legalize(Some(&song_name));
    song.singers = legalize(Some(&singers));

    let mut album = str_field(item, &["AlbumName", "album_name", "albumname"]);
    if album.is_empty() {
        if let Some(node) = item.get("albuminfo") {
            album = str_field(node, &["name", "albumname"]);
        }
    }
    song.album = legalize(Some(&album));

    song.duration_s = i64_field(item, &["Duration", "duration", "timelen", "timelength"]).max(0) as u64;
    if song.duration_s == 0 {
        song.duration_s = info
            .as_ref()
            .map(|i| i64_field(i, &["timeLength"]).max(0) as u64)
            .unwrap_or(0);
    }
    song.duration = hms(song.duration_s);
    song.cover_url = cover_of(item, info.as_ref());
    song.bitrate = info
        .as_ref()
        .map(|i| i64_field(i, &["bitRate"]))
        .filter(|b| *b > 0)
        .map(|b| b as u32);

    if song.song_name.is_empty() {
        return Err(anyhow!("歌曲名为空"));
    }

    let mut size = info
        .as_ref()
        .map(|i| i64_field(i, &["fileSize"]).max(0) as u64)
        .unwrap_or(0);
    if size == 0 {
        size = i64_field(item, &["FileSize", "size"]).max(0) as u64;
    }

    let dl = dl_headers();
    let mut usable = false;
    for url in candidate_urls(&hash, info.as_ref()).await {
        let probe = http::probe(&url, &dl).await;
        if probe.ok && !probe.ext.is_empty() {
            song.download_url = probe.final_url;
            song.ext = probe.ext;
            if probe.size > 0 {
                size = probe.size;
            }
            usable = true;
            break;
        }
    }
    if !usable {
        return Err(anyhow!("酷狗音频地址不可用（多为付费曲目）"));
    }
    song.file_size_bytes = size;
    song.file_size = byte2mb(size);
    song.headers = dl;

    let lyric_keyword = if file_name.is_empty() { raw_name } else { file_name };
    song.lyric = fetch_lyric(&hash, &lyric_keyword, song.duration_s).await;
    Ok(song)
}

/// 按并发上限逐首解析，无法取到真实地址的直接丢弃。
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

/// 搜索并直接返回带真实下载地址的歌曲。
pub async fn search(ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let limit = ctx.limit.clamp(1, 100);
    let items = search_items(keyword, limit).await?;
    let mut songs = build_all(items, limit).await;
    songs.truncate(limit);
    Ok(songs)
}

/// 歌单 ID：优先 ?id=，否则取路径末段并去掉 .html/.htm。
fn playlist_id(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    for (key, value) in parsed.query_pairs() {
        if key == "id" && !value.is_empty() {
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

/// 歌单签名：md5(secret + 排序后的查询串 + secret)。
fn playlist_signature(query: &str) -> String {
    let mut parts: Vec<&str> = query.split('&').collect();
    parts.sort();
    md5_hex(&format!("{}{}{}", PLAYLIST_SECRET, parts.join(""), PLAYLIST_SECRET))
}

fn playlist_headers() -> http::Headers {
    let client_time = crate::util::now_secs().to_string();
    let mut h = http::headers(&[
        ("User-Agent", "Android9-AndroidPhone-11239-18-0-playlist-wifi"),
        ("x-router", "pubsongscdn.kugou.com"),
        ("mid", "239526275778893399526700786998289824956"),
        ("dfid", "-"),
        ("clienttime", client_time.as_str()),
    ]);
    h.insert("Host".to_string(), "gatewayretry.kugou.com".to_string());
    h
}

pub async fn parse_playlist(ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let id = playlist_id(url).ok_or_else(|| anyhow!("无法从链接中解析酷狗歌单 ID: {url}"))?;
    let h = playlist_headers();
    let mut tracks: Vec<Value> = Vec::new();
    let mut total = 0u64;
    for page in 1..=20u32 {
        let query = format!(
            "specialid={id}&need_sort=1&module=CloudMusic&clientver=11239&pagesize=300&specalidpgc={id}&userid=0&page={page}&type=0&area_code=1&appid=1005"
        );
        let signature = playlist_signature(&query);
        let api = format!(
            "http://gatewayretry.kugou.com/v2/get_other_list_file?{}&signature={}",
            query, signature
        );
        let resp = match http::get_json(&api, &h).await {
            Ok(v) => v,
            Err(_) => break,
        };
        let info = resp
            .get("data")
            .and_then(|d| d.get("info"))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if info.is_empty() {
            break;
        }
        total = total.max(
            resp.get("data")
                .and_then(|d| d.get("count"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        );
        tracks.extend(info);
        if total > 0 && tracks.len() as u64 >= total {
            break;
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut unique: Vec<Value> = Vec::new();
    for track in tracks {
        let hash = str_field(&track, &["hash", "FileHash"]).trim().to_lowercase();
        if hash.is_empty() || !seen.insert(hash) {
            continue;
        }
        unique.push(track);
    }

    let max = ctx.limit.saturating_mul(10).max(ctx.limit);
    Ok(build_all(unique, max).await)
}
