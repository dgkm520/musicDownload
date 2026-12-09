use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 与 musicdl SongInfo 对齐的歌曲信息。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Song {
    pub source: String,
    pub root_source: Option<String>,
    pub song_name: String,
    pub singers: String,
    pub album: String,
    pub ext: String,
    pub file_size: String,
    pub file_size_bytes: u64,
    pub duration: String,
    pub duration_s: u64,
    pub bitrate: Option<u32>,
    pub codec: Option<String>,
    pub cover_url: Option<String>,
    pub lyric: Option<String>,
    pub download_url: String,
    pub headers: HashMap<String, String>,
    pub identifier: String,
    pub protocol: String,
}

pub const PROTOCOL_HTTP: &str = "HTTP";

impl Song {
    pub fn new(source: &str) -> Self {
        Self {
            source: source.to_string(),
            protocol: PROTOCOL_HTTP.to_string(),
            ..Default::default()
        }
    }

    pub fn valid(&self) -> bool {
        self.download_url.starts_with("http") && !self.ext.is_empty() && self.ext != "NULL"
    }
}
