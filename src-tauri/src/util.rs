use regex::Regex;
use std::time::{SystemTime, UNIX_EPOCH};

/// 把显示用的秒数格式化为 mm:ss / hh:mm:ss。
pub fn hms(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

/// 从 "03:45" / "1:02:03" / "225.6" 之类的文本解析秒数。
pub fn parse_duration_text(text: &str) -> u64 {
    let text = text.trim().replace('：', ":");
    if text.is_empty() || text == "NULL" {
        return 0;
    }
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        let nums: Vec<f64> = parts.iter().filter_map(|p| p.trim().parse::<f64>().ok()).collect();
        return match nums.len() {
            1 => nums[0] as u64,
            2 => (nums[0] * 60.0 + nums[1]) as u64,
            _ => (nums[nums.len() - 3] * 3600.0
                + nums[nums.len() - 2] * 60.0
                + nums[nums.len() - 1]) as u64,
        };
    }
    text.parse::<f64>().unwrap_or(0.0) as u64
}

/// 将毫秒时长格式化为 mm:ss。
pub fn hms_ms(ms: u64) -> String {
    hms(ms / 1000)
}

/// 清理字符串中的控制字符和多余空白，避免写文件名时出错。
pub fn legalize(input: Option<&str>) -> String {
    match input {
        Some(s) => {
            let mut out = String::with_capacity(s.len());
            let mut last_space = false;
            for ch in decode_entities(s).chars() {
                if ch.is_control() {
                    continue;
                }
                if ch == ' ' || ch == '\u{3000}' {
                    if last_space {
                        continue;
                    }
                    last_space = true;
                    out.push(' ');
                } else {
                    last_space = false;
                    out.push(ch);
                }
            }
            out.trim().to_string()
        }
        None => String::new(),
    }
}

/// 轻量 HTML 实体解码（不需要引入额外依赖）。
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '&' {
            let rest: String = bytes[i..].iter().take(12).collect();
            if let Some(semi) = rest.find(';') {
                let entity = &rest[1..semi];
                let decoded = match entity {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => {
                        if let Some(num) = entity.strip_prefix('#') {
                            let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                                u32::from_str_radix(hex, 16).ok()
                            } else {
                                num.parse::<u32>().ok()
                            };
                            code.and_then(char::from_u32)
                        } else {
                            None
                        }
                    }
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += semi + 1;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

static INVALID_CHARS: once_cell::sync::Lazy<Regex> =
    once_cell::sync::Lazy::new(|| Regex::new(r#"[\\/:*?"<>|\r\n\t]"#).unwrap());
static MULTI_DASH: once_cell::sync::Lazy<Regex> =
    once_cell::sync::Lazy::new(|| Regex::new(r"-{2,}").unwrap());

/// Windows 文件名清理：非法字符替换为下划线，去掉结尾的点和空格。
pub fn sanitize_filename(name: &str) -> String {
    let replaced = INVALID_CHARS.replace_all(name, "_");
    let collapsed = MULTI_DASH.replace_all(&replaced, "-");
    let trimmed = collapsed.trim().trim_matches('.').trim_end_matches([' ', '.']).to_string();
    if trimmed.is_empty() {
        "未命名".to_string()
    } else if trimmed.chars().count() > 120 {
        trimmed.chars().take(120).collect()
    } else {
        trimmed
    }
}

/// 当前 Unix 秒数。
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 字节数转 "x.xx MB"。
pub fn byte2mb(size: u64) -> String {
    let mb = (size as f64) / 1024.0 / 1024.0;
    if mb <= 0.0 {
        "NULL".to_string()
    } else {
        format!("{:.2} MB", mb)
    }
}

/// 拆分 "歌手A、歌手B" 之类的组合歌手。
pub fn split_singers(singers: &str) -> Vec<String> {
    let mut parts: Vec<String> = Regex::new(r"[、,，/&;]")
        .unwrap()
        .split(singers)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() && !singers.trim().is_empty() {
        parts.push(singers.trim().to_string());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parse() {
        assert_eq!(parse_duration_text("03:45"), 225);
        assert_eq!(parse_duration_text("1:02:03"), 3723);
        assert_eq!(parse_duration_text("225"), 225);
    }

    #[test]
    fn file_sanitize() {
        assert_eq!(sanitize_filename("a/b:c*d?e"), "a_b_c_d_e");
        assert_eq!(sanitize_filename("  ..  "), "未命名");
    }
}
