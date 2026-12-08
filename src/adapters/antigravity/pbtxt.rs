use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct AnnotationMeta {
    pub title: Option<String>,
    pub archived: bool,
    pub pinned: bool,
    pub starred: bool,
    pub last_user_view_epoch: Option<i64>,
}

/// Lightweight parser for Antigravity `annotations/<uuid>.pbtxt`.
/// Handles both plain UTF-8 strings and protobuf octal-escaped UTF-8 sequences.
pub fn parse_annotation_file(path: &Path) -> AnnotationMeta {
    let Ok(content) = fs::read_to_string(path) else {
        return AnnotationMeta::default();
    };
    parse_annotation_str(&content)
}

pub fn parse_annotation_str(content: &str) -> AnnotationMeta {
    let mut meta = AnnotationMeta::default();

    if let Some(title) = extract_quoted_field(content, "title") {
        if !title.trim().is_empty() {
            meta.title = Some(title);
        }
    }

    meta.archived = extract_bool_field(content, "archived").unwrap_or(false);
    meta.pinned = extract_bool_field(content, "pinned").unwrap_or(false);
    meta.starred = extract_bool_field(content, "starred").unwrap_or(false);
    meta.last_user_view_epoch = extract_timestamp_seconds(content, "last_user_view_time");

    meta
}

fn find_field_colon(content: &str, field: &str) -> Option<usize> {
    let bytes = content.as_bytes();
    let fbytes = field.as_bytes();
    let mut i = 0;
    while i + fbytes.len() < bytes.len() {
        if &bytes[i..i + fbytes.len()] == fbytes {
            let boundary_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_';
            if boundary_ok {
                let mut j = i + fbytes.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    return Some(j + 1);
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_bool_field(content: &str, field: &str) -> Option<bool> {
    let start = find_field_colon(content, field)?;
    let rest = content[start..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn extract_timestamp_seconds(content: &str, field: &str) -> Option<i64> {
    let start = find_field_colon(content, field)?;
    let rest = content[start..].trim_start();
    let brace_start = rest.find('{')?;
    let brace_end = rest[brace_start..].find('}')?;
    let inner = &rest[brace_start + 1..brace_start + brace_end];
    let sec_start = find_field_colon(inner, "seconds")?;
    let sec_rest = inner[sec_start..].trim_start();
    let digits: String = sec_rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    digits.parse::<i64>().ok()
}

fn extract_quoted_field(content: &str, field: &str) -> Option<String> {
    let start = find_field_colon(content, field)?;
    let rest = content[start..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }

    let bytes = rest.as_bytes();
    let mut i = 1;
    let mut out: Vec<u8> = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            break;
        }
        if b == b'\\' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            match next {
                b'n' => {
                    out.push(b'\n');
                    i += 2;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 2;
                }
                b't' => {
                    out.push(b'\t');
                    i += 2;
                }
                b'"' => {
                    out.push(b'"');
                    i += 2;
                }
                b'\\' => {
                    out.push(b'\\');
                    i += 2;
                }
                b'0'..=b'7' => {
                    // Protobuf text format octal byte escape: up to 3 octal digits
                    let mut val: u8 = 0;
                    let mut count = 0;
                    let mut k = i + 1;
                    while k < bytes.len() && count < 3 && (b'0'..=b'7').contains(&bytes[k]) {
                        val = val.wrapping_mul(8).wrapping_add(bytes[k] - b'0');
                        k += 1;
                        count += 1;
                    }
                    out.push(val);
                    i = k;
                }
                _ => {
                    out.push(next);
                    i += 2;
                }
            }
        } else {
            out.push(b);
            i += 1;
        }
    }

    Some(String::from_utf8_lossy(&out).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_utf8_and_flags() {
        let raw = r#"title:"制作动态头像"  archived:true  pinned:false starred:true  last_user_view_time:{seconds:1793154216  nanos:318000000}"#;
        let meta = parse_annotation_str(raw);
        assert_eq!(meta.title.as_deref(), Some("制作动态头像"));
        assert!(meta.archived);
        assert!(!meta.pinned);
        assert!(meta.starred);
        assert_eq!(meta.last_user_view_epoch, Some(1793154216));
    }

    #[test]
    fn parses_octal_utf8_escapes() {
        // "测试" in UTF-8 bytes: E6 B5 8B E8 AF 95 -> \346\265\213\350\257\225
        let raw = r#"title:"\346\265\213\350\257\225 \"Quote\"" archived:false"#;
        let meta = parse_annotation_str(raw);
        assert_eq!(meta.title.as_deref(), Some("测试 \"Quote\""));
        assert!(!meta.archived);
    }
}
