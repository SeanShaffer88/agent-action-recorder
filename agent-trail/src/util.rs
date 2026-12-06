use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_millis_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn format_unix_ms_iso8601(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let millis = (ms % 1000) as u32;
    format_unix_secs_iso8601(secs, millis)
}

pub fn format_unix_secs_iso8601(secs: i64, millis: u32) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", y, m, d, hh, mm, ss, millis)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn fnv1a64(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:016x}", hash)
}

pub fn redact_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = match_secret_prefix(&bytes[i..]) {
            out.push_str("[REDACTED]");
            i += len;
        } else {
            let ch_len = utf8_len(bytes[i]);
            out.push_str(&text[i..i + ch_len]);
            i += ch_len;
        }
    }
    for (key, value) in std::env::vars_os() {
        let (Some(key), Some(value)) = (key.to_str(), value.to_str()) else { continue; };
        let sensitive_key = ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASS"]
            .iter()
            .any(|k| key.to_uppercase().contains(k));
        if sensitive_key && value.len() >= 8 {
            out = out.replace(value, "[REDACTED]");
        }
    }
    out
}

/// Scrub every string at the persistence boundary, including nested event details.
pub fn redact_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => *s = redact_text(s),
        serde_json::Value::Array(values) => values.iter_mut().for_each(redact_value),
        serde_json::Value::Object(values) => {
            let original = std::mem::take(values);
            for (key, mut value) in original {
                let lower = key.to_ascii_lowercase();
                if ["password", "passwd", "secret", "token", "api_key", "apikey", "private_key", "authorization"]
                    .iter().any(|s| lower.contains(s))
                {
                    value = serde_json::Value::String("[REDACTED]".into());
                } else {
                    redact_value(&mut value);
                }
                values.insert(redact_text(&key), value);
            }
        }
        _ => {}
    }
}

fn utf8_len(b: u8) -> usize {
    if b < 0x80 { 1 } else if b < 0xE0 { 2 } else if b < 0xF0 { 3 } else { 4 }
}

fn is_secret_tail_char(h: u8) -> bool {
    h.is_ascii_alphanumeric() || h == b'_' || h == b'-'
}

fn match_secret_prefix(hay: &[u8]) -> Option<usize> {
    for (prefix, _, min_tail) in SECRET_PREFIXES {
        let pb = prefix.as_bytes();
        if hay.len() < pb.len() || !hay.starts_with(pb) {
            continue;
        }
        let mut len = pb.len();
        while len < hay.len() && is_secret_tail_char(hay[len]) {
            len += 1;
        }
        if len - pb.len() >= *min_tail {
            return Some(len);
        }
    }
    if hay.starts_with(b"-----BEGIN ") {
        if let Some(end) = find_subslice(hay, b"-----END ") {
            if let Some(end2) = find_subslice(&hay[end + 9..], b"-----") {
                return Some(end + 9 + end2 + 5);
            }
        }
        // Truncated/private multiline blocks must fail closed.
        return Some(hay.len());
    }
    None
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

const SECRET_PREFIXES: &[(&str, u8, usize)] = &[
    ("sk-ant-", 0, 16),
    ("sk-", 0, 16),
    ("ghp_", 0, 20),
    ("gho_", 0, 20),
    ("ghu_", 0, 20),
    ("ghs_", 0, 20),
    ("ghr_", 0, 20),
    ("github_pat_", 0, 20),
    ("xoxb-", 0, 10),
    ("xoxp-", 0, 10),
    ("AKIA", 0, 16),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_epoch() {
        assert_eq!(format_unix_secs_iso8601(0, 0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn iso8601_known_date() {
        assert_eq!(format_unix_secs_iso8601(1_767_225_600, 123), "2026-01-01T00:00:00.123Z");
    }

    #[test]
    fn redact_api_keys() {
        let out = redact_text("key sk-abcdefghijklmnop123456 and ghp_ABCDEFGHIJKLMNOPQRST1234 end");
        assert!(!out.contains("sk-abcdefghijklmnop123456"));
        assert!(!out.contains("ghp_ABCDEFGHIJKLMNOPQRST1234"));
        assert_eq!(out.matches("[REDACTED]").count(), 2);
    }

    #[test]
    fn redact_private_key_block() {
        let out = redact_text("before -----BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY----- after");
        assert!(!out.contains("abc"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn benign_text_untouched() {
        assert_eq!(redact_text("echo hello world"), "echo hello world");
    }

    #[test]
    fn fnv_stable() {
        assert_eq!(fnv1a64(b"hello"), fnv1a64(b"hello"));
        assert_ne!(fnv1a64(b"hello"), fnv1a64(b"world"));
    }
}
