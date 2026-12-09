use crate::http;
use crate::song::Song;
use anyhow::{anyhow, Result};

pub mod apple;
pub mod deezer;
pub mod fivesing;
pub mod jamendo;
pub mod joox;
pub mod kugou;
pub mod kuwo;
pub mod migu;
pub mod netease;
pub mod qianqian;
pub mod qobuz;
pub mod qq;
pub mod soda;
pub mod soundcloud;
pub mod spotify;
pub mod streetvoice;
pub mod tidal;

pub struct Ctx {
    pub limit: usize,
}

pub struct Meta {
    pub id: &'static str,
    pub cn: &'static str,
}

pub const ALL_SOURCES: &[Meta] = &[
    Meta { id: "AppleMusicClient", cn: "苹果音乐" },
    Meta { id: "DeezerMusicClient", cn: "Deezer" },
    Meta { id: "FiveSingMusicClient", cn: "5sing" },
    Meta { id: "JamendoMusicClient", cn: "Jamendo" },
    Meta { id: "JooxMusicClient", cn: "Joox" },
    Meta { id: "KuwoMusicClient", cn: "酷我音乐" },
    Meta { id: "KugouMusicClient", cn: "酷狗音乐" },
    Meta { id: "MiguMusicClient", cn: "咪咕音乐" },
    Meta { id: "NeteaseMusicClient", cn: "网易云音乐" },
    Meta { id: "QQMusicClient", cn: "QQ音乐" },
    Meta { id: "QianqianMusicClient", cn: "千千音乐" },
    Meta { id: "QobuzMusicClient", cn: "Qobuz" },
    Meta { id: "SoundCloudMusicClient", cn: "SoundCloud" },
    Meta { id: "StreetVoiceMusicClient", cn: "StreetVoice" },
    Meta { id: "SodaMusicClient", cn: "汽水音乐" },
    Meta { id: "SpotifyMusicClient", cn: "Spotify" },
    Meta { id: "TIDALMusicClient", cn: "TIDAL" },
];

pub fn display_name(id: &str) -> &'static str {
    ALL_SOURCES.iter().find(|m| m.id == id).map(|m| m.cn).unwrap_or("未知音源")
}

pub async fn search(source_id: &str, ctx: &Ctx, keyword: &str) -> Result<Vec<Song>> {
    let mut songs = match source_id {
        "KuwoMusicClient" => kuwo::search(ctx, keyword).await?,
        "MiguMusicClient" => migu::search(ctx, keyword).await?,
        "QianqianMusicClient" => qianqian::search(ctx, keyword).await?,
        "NeteaseMusicClient" => netease::search(ctx, keyword).await?,
        "SodaMusicClient" => soda::search(ctx, keyword).await?,
        "FiveSingMusicClient" => fivesing::search(ctx, keyword).await?,
        "JamendoMusicClient" => jamendo::search(ctx, keyword).await?,
        "JooxMusicClient" => joox::search(ctx, keyword).await?,
        "KugouMusicClient" => kugou::search(ctx, keyword).await?,
        "QQMusicClient" => qq::search(ctx, keyword).await?,
        "DeezerMusicClient" => deezer::search(ctx, keyword).await?,
        "SoundCloudMusicClient" => soundcloud::search(ctx, keyword).await?,
        "StreetVoiceMusicClient" => streetvoice::search(ctx, keyword).await?,
        "AppleMusicClient" => apple::search(ctx, keyword).await?,
        "QobuzMusicClient" => qobuz::search(ctx, keyword).await?,
        "SpotifyMusicClient" => spotify::search(ctx, keyword).await?,
        "TIDALMusicClient" => tidal::search(ctx, keyword).await?,
        other => return Err(anyhow!("{} 音源尚未移植", display_name(other))),
    };
    songs.truncate(ctx.limit);
    Ok(songs)
}

pub async fn parse_playlist(source_id: &str, ctx: &Ctx, url: &str) -> Result<Vec<Song>> {
    let mut songs = match source_id {
        "KuwoMusicClient" => kuwo::parse_playlist(ctx, url).await?,
        "MiguMusicClient" => migu::parse_playlist(ctx, url).await?,
        "QianqianMusicClient" => qianqian::parse_playlist(ctx, url).await?,
        "NeteaseMusicClient" => netease::parse_playlist(ctx, url).await?,
        "SodaMusicClient" => soda::parse_playlist(ctx, url).await?,
        "FiveSingMusicClient" => fivesing::parse_playlist(ctx, url).await?,
        "JamendoMusicClient" => jamendo::parse_playlist(ctx, url).await?,
        "JooxMusicClient" => joox::parse_playlist(ctx, url).await?,
        "KugouMusicClient" => kugou::parse_playlist(ctx, url).await?,
        "QQMusicClient" => qq::parse_playlist(ctx, url).await?,
        "DeezerMusicClient" => deezer::parse_playlist(ctx, url).await?,
        "SoundCloudMusicClient" => soundcloud::parse_playlist(ctx, url).await?,
        "StreetVoiceMusicClient" => streetvoice::parse_playlist(ctx, url).await?,
        "AppleMusicClient" => apple::parse_playlist(ctx, url).await?,
        "QobuzMusicClient" => qobuz::parse_playlist(ctx, url).await?,
        "SpotifyMusicClient" => spotify::parse_playlist(ctx, url).await?,
        "TIDALMusicClient" => tidal::parse_playlist(ctx, url).await?,
        other => return Err(anyhow!("{} 暂不支持歌单解析", display_name(other))),
    };
    songs.truncate(ctx.limit.saturating_mul(10));
    Ok(songs)
}

/// 把 musicdl 常见字段名（大写下划线 / 大小写混排）统一取出。
pub fn field<'a>(v: &'a serde_json::Value, names: &[&str]) -> Option<&'a serde_json::Value> {
    for name in names {
        if let Some(found) = v.get(*name) {
            if !found.is_null() {
                return Some(found);
            }
        }
    }
    None
}

pub fn str_field(v: &serde_json::Value, names: &[&str]) -> String {
    field(v, names)
        .map(|f| match f {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => String::new(),
        })
        .unwrap_or_default()
}

pub fn i64_field(v: &serde_json::Value, names: &[&str]) -> i64 {
    let text = str_field(v, names);
    text.trim().parse::<f64>().map(|f| f as i64).unwrap_or_else(|_| {
        crate::util::parse_duration_text(&text) as i64
    })
}

/// 构建下载用的请求头集合。
pub fn dl_headers(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    http::headers(pairs)
}
