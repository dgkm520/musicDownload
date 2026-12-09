use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use reqwest::{Client, Response};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub static CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .user_agent(UA)
        .cookie_store(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .expect("build reqwest client")
});

pub type Headers = HashMap<String, String>;

/// 与 url::form_urlencoded::Serializer 等价、但实现 Send 的查询串构造器。
pub struct Qs(String);

impl Qs {
    pub fn new() -> Self {
        Self(String::new())
    }

    pub fn append_pair(&mut self, key: &str, value: &str) {
        if !self.0.is_empty() {
            self.0.push('&');
        }
        self.0
            .extend(url::form_urlencoded::byte_serialize(key.as_bytes()));
        self.0.push('=');
        self.0
            .extend(url::form_urlencoded::byte_serialize(value.as_bytes()));
    }

    pub fn finish(self) -> String {
        self.0
    }
}

/// 下载用客户端：不设总超时，避免大文件被 reqwest 的全局超时打断。
pub static DOWNLOAD_CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .user_agent(UA)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(900))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .expect("build download client")
});

pub fn headers(pairs: &[(&str, &str)]) -> Headers {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn apply(mut req: reqwest::RequestBuilder, h: &Headers) -> reqwest::RequestBuilder {
    for (k, v) in h {
        req = req.header(k.as_str(), v.as_str());
    }
    req
}

pub async fn get(url: &str, h: &Headers) -> Result<Response> {
    let resp = apply(CLIENT.get(url), h).send().await?;
    Ok(resp)
}

pub async fn get_text(url: &str, h: &Headers) -> Result<String> {
    let resp = apply(CLIENT.get(url), h).send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(anyhow!("HTTP {} <= {}", status.as_u16(), url));
    }
    Ok(text)
}

pub async fn get_json(url: &str, h: &Headers) -> Result<Value> {
    let text = get_text(url, h).await?;
    parse_json_lenient(&text)
}

pub async fn post_form(url: &str, form: &[(&str, String)], h: &Headers) -> Result<String> {
    let resp = apply(CLIENT.post(url).form(form), h).send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(anyhow!("HTTP {} <= {}", status.as_u16(), url));
    }
    Ok(text)
}

pub async fn post_json(url: &str, body: &Value, h: &Headers) -> Result<Value> {
    let resp = apply(CLIENT.post(url).json(body), h).send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(anyhow!("HTTP {} <= {}", status.as_u16(), url));
    }
    parse_json_lenient(&text)
}

/// 容忍 JSONP 包裹与轻微非法 JSON 的解析。
pub fn parse_json_lenient(text: &str) -> Result<Value> {
    let mut body = text.trim().trim_start_matches('\u{feff}').trim().to_string();
    if body.is_empty() {
        return Err(anyhow!("empty response"));
    }
    if let Ok(v) = serde_json::from_str::<Value>(&body) {
        return Ok(v);
    }
    if let (Some(start), Some(end)) = (body.find('{'), body.rfind('}')) {
        if start < end {
            body = body[start..=end].to_string();
            if let Ok(v) = serde_json::from_str::<Value>(&body) {
                return Ok(v);
            }
        }
    }
    if let (Some(start), Some(end)) = (body.find('['), body.rfind(']')) {
        if start < end {
            if let Ok(v) = serde_json::from_str::<Value>(&body[start..=end]) {
                return Ok(v);
            }
        }
    }
    Err(anyhow!("invalid json: {}", truncate(&body, 120)))
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "wav", "ogg", "opus", "ape", "wma", "mgg", "mflac", "qmcflac",
    "kgm", "ncm", "m4b", "aiff", "dsf", "dff", "mka", "webm",
];

pub fn is_audio_ext(ext: &str) -> bool {
    AUDIO_EXTS.contains(&ext.to_lowercase().as_str())
}

fn ext_from_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let name = parsed.path_segments()?.last()?;
    let ext = name.rsplit('.').next()?;
    if ext.len() > 5 || ext.contains('/') {
        return None;
    }
    let ext = ext.to_lowercase();
    if is_audio_ext(&ext) {
        Some(ext)
    } else {
        None
    }
}

fn ext_from_content_type(ctype: &str) -> Option<String> {
    let ctype = ctype.split(';').next().unwrap_or("").trim().to_lowercase();
    let ext = match ctype.as_str() {
        "audio/mpeg" | "audio/mp3" | "audio/x-mp3" => "mp3",
        "audio/flac" | "audio/x-flac" | "application/flac" | "application/x-flac" => "flac",
        "audio/mp4" | "audio/x-m4a" | "video/mp4" | "audio/x-m4p" => "m4a",
        "audio/aac" | "audio/x-aac" => "aac",
        "audio/wav" | "audio/wave" | "audio/x-wav" => "wav",
        "audio/ogg" | "application/ogg" | "audio/x-ogg" => "ogg",
        "audio/opus" => "opus",
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" => "m3u8",
        _ => return None,
    };
    Some(ext.to_string())
}

fn ext_from_disposition(value: &str) -> Option<String> {
    for part in value.split(';') {
        let part = part.trim();
        if let Some(name) = part.strip_prefix("filename=").or_else(|| part.strip_prefix("filename*=")) {
            let name = name.trim_matches('"');
            let name = name.rsplit("''").next().unwrap_or(name);
            let decoded = percent_encoding::percent_decode_str(name).decode_utf8_lossy();
            if let Some(ext) = decoded.rsplit('.').next() {
                let ext = ext.to_lowercase();
                if is_audio_ext(&ext) {
                    return Some(ext);
                }
            }
        }
    }
    None
}

pub fn sniff_ext(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 4 {
        return None;
    }
    let head = |n: usize| -> &[u8] { &bytes[..bytes.len().min(n)] };
    if head(3) == b"ID3" || (bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0) {
        return Some("mp3".into());
    }
    if head(4) == b"fLaC" {
        return Some("flac".into());
    }
    if head(4) == b"OggS" {
        return Some("ogg".into());
    }
    if head(4) == b"RIFF" && bytes.len() >= 12 && &bytes[8..12] == b"WAVE" {
        return Some("wav".into());
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return Some("m4a".into());
    }
    if head(7) == b"#EXTM3U" {
        return Some("m3u8".into());
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub ok: bool,
    pub final_url: String,
    pub ext: String,
    pub size: u64,
    pub content_type: String,
    pub status: u16,
    pub reason: String,
}

fn size_from_headers(resp: &Response) -> u64 {
    if let Some(len) = resp.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()) {
        if let Ok(n) = len.trim().parse::<u64>() {
            return n;
        }
    }
    if let Some(range) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
        if let Some(total) = range.rsplit('/').next() {
            if let Ok(n) = total.trim().parse::<u64>() {
                return n;
            }
        }
    }
    0
}

/// 探测下载地址是否可用，并推断音频扩展名与文件大小。
pub async fn probe(url: &str, extra_headers: &Headers) -> Probe {
    let mut probe = Probe {
        final_url: url.to_string(),
        ..Default::default()
    };
    if !url.starts_with("http") {
        probe.reason = "URL 非法".into();
        return probe;
    }

    // 1) HEAD 探测
    let head = apply(CLIENT.head(url), extra_headers).send().await;
    if let Ok(resp) = head {
        probe.status = resp.status().as_u16();
        probe.final_url = resp.url().to_string();
        probe.content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        probe.size = size_from_headers(&resp);
        if resp.status().is_success() {
            let ctype = probe.content_type.clone();
            let cd = resp
                .headers()
                .get(CONTENT_DISPOSITION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let ext = ext_from_url(url)
                .or_else(|| ext_from_url(&probe.final_url))
                .or_else(|| ext_from_disposition(&cd))
                .or_else(|| ext_from_content_type(&ctype));
            if let Some(ext) = ext {
                probe.ext = ext;
                probe.ok = true;
                probe.reason = "HEAD 探测成功".into();
                return probe;
            }
        } else {
            probe.reason = format!("HEAD 返回 {}", probe.status);
        }
    }

    // 2) 带 Range 的 GET，只读首块用于嗅探
    let mut req = apply(CLIENT.get(url), extra_headers);
    req = req.header(RANGE, "bytes=0-8191");
    match req.send().await {
        Ok(mut resp) => {
            probe.status = resp.status().as_u16();
            probe.final_url = resp.url().to_string();
            let ctype = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            probe.content_type = ctype.clone();
            if probe.size == 0 {
                probe.size = size_from_headers(&resp);
            }
            if !resp.status().is_success() && resp.status().as_u16() != 206 {
                probe.ok = false;
                probe.reason = format!("GET 返回 {}", probe.status);
                return probe;
            }
            let sample = match resp.chunk().await {
                Ok(Some(chunk)) => chunk,
                _ => Default::default(),
            };
            let ext = ext_from_url(url)
                .or_else(|| ext_from_url(&probe.final_url))
                .or_else(|| ext_from_content_type(&ctype))
                .or_else(|| sniff_ext(&sample))
                .or_else(|| {
                    let text = String::from_utf8_lossy(&sample[..sample.len().min(64)]).to_lowercase();
                    if text.contains("<html") || text.contains("<!doctype") || text.starts_with('{')
                    {
                        None
                    } else {
                        sniff_ext(&sample)
                    }
                });
            match ext {
                Some(ext) if ext != "m3u8" => {
                    probe.ext = ext;
                    probe.ok = true;
                    probe.reason = "GET 嗅探成功".into();
                }
                Some(ext) => {
                    probe.ext = ext;
                    probe.ok = true;
                    probe.reason = "HLS 播放列表".into();
                }
                None => {
                    probe.reason = format!(
                        "无法识别音频类型 (ctype={}, 样本={})",
                        ctype,
                        truncate(&String::from_utf8_lossy(&sample[..sample.len().min(40)]), 40)
                    );
                }
            }
        }
        Err(err) => {
            probe.reason = format!("GET 失败: {}", err);
        }
    }
    probe
}

/// 对已探测通过的地址取最终下载地址（跟随重定向后的地址）。
pub async fn resolve_final_url(url: &str, extra_headers: &Headers) -> String {
    match apply(CLIENT.head(url), extra_headers).send().await {
        Ok(resp) if resp.status().is_success() => resp.url().to_string(),
        _ => url.to_string(),
    }
}
