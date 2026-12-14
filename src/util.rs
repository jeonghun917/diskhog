//! Formatting helpers: human-readable sizes and terminal-width-aware text.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Format a byte count with binary (1024) units, labelled the way Windows
/// Explorer labels them (`KB`, `MB`, `GB`, ...).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 { format!("{value:.0} {}", UNITS[unit]) } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// Parse a size such as `100MB`, `1.5G`, `512k` or `4096` (binary units).
pub fn parse_size(s: &str) -> Result<u64, String> {
    let t = s.trim();
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(t.len());
    let (number, unit) = t.split_at(split);
    let value: f64 = number.parse().map_err(|_| format!("invalid size: {s:?}"))?;
    let multiplier: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        _ => return Err(format!("unknown unit in {s:?} (use B, KB, MB, GB or TB)")),
    };
    Ok((value * multiplier as f64).round() as u64)
}

/// Format a count with thousands separators: `1234567` -> `1,234,567`.
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Display width of `s` in terminal columns (Hangul and CJK count as 2).
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Shorten `s` to at most `max` columns. Long text keeps its start and end
/// with `…` in the middle, so both the drive and the file name stay visible.
pub fn truncate_middle(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".chars().take(max).collect();
    }
    let budget = max - 1; // one column for the ellipsis
    let head_budget = budget / 2;
    let tail_budget = budget - head_budget;

    let mut head = String::new();
    let mut used = 0;
    for ch in s.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > head_budget {
            break;
        }
        head.push(ch);
        used += w;
    }

    let mut tail: Vec<char> = Vec::new();
    used = 0;
    for ch in s.chars().rev() {
        let w = ch.width().unwrap_or(0);
        if used + w > tail_budget {
            break;
        }
        tail.push(ch);
        used += w;
    }
    tail.reverse();

    let mut out = head;
    out.push('…');
    out.extend(tail);
    out
}

/// Shorten `s` to at most `max` columns, keeping the start and ending in `…`.
pub fn truncate_end(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Pad `s` on the right with spaces to `cols` columns.
pub fn pad_right(s: &str, cols: usize) -> String {
    let w = width(s);
    if w >= cols { s.to_string() } else { format!("{s}{}", " ".repeat(cols - w)) }
}

/// Pad `s` on the left with spaces to `cols` columns.
pub fn pad_left(s: &str, cols: usize) -> String {
    let w = width(s);
    if w >= cols { s.to_string() } else { format!("{}{s}", " ".repeat(cols - w)) }
}

/// A horizontal bar `cols` wide, filled in proportion to `fraction` (0..=1),
/// with eighth-block precision.
pub fn bar(fraction: f64, cols: usize) -> String {
    const PARTIAL: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    let fraction = fraction.clamp(0.0, 1.0);
    let eighths = (fraction * cols as f64 * 8.0).round() as usize;
    let full = eighths / 8;
    let rem = eighths % 8;
    let mut out = "█".repeat(full.min(cols));
    if full < cols {
        if rem > 0 {
            out.push(PARTIAL[rem]);
        }
        let shown = full + usize::from(rem > 0);
        out.push_str(&"·".repeat(cols - shown));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5 * 1024 * 1024 * 1024), "5.0 GB");
        assert_eq!(format_size(250 * 1024 * 1024), "250 MB");
    }

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_size("0"), Ok(0));
        assert_eq!(parse_size("4096"), Ok(4096));
        assert_eq!(parse_size("1KB"), Ok(1024));
        assert_eq!(parse_size("100MB"), Ok(100 << 20));
        assert_eq!(parse_size("1.5g"), Ok(3 << 29));
        assert_eq!(parse_size(" 2 GiB "), Ok(2 << 30));
        assert!(parse_size("ten").is_err());
        assert!(parse_size("10XB").is_err());
    }

    #[test]
    fn counts_get_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1,000");
        assert_eq!(format_count(1234567), "1,234,567");
    }

    #[test]
    fn truncation_respects_wide_characters() {
        let s = "카카오톡 받은 파일";
        assert_eq!(width(s), 18);
        let t = truncate_middle(s, 9);
        assert!(width(&t) <= 9, "{t:?} is {} wide", width(&t));
        assert!(t.contains('…'));
        assert_eq!(truncate_middle("short", 10), "short");

        let t = truncate_end("◀ 확인 · 가상 디스크 (WSL, Docker)", 14);
        assert!(width(&t) <= 14, "{t:?}");
        assert!(t.starts_with("◀ 확인") && t.ends_with('…'));
        assert_eq!(truncate_end("short", 10), "short");
    }

    #[test]
    fn bars_have_exact_width() {
        for f in [0.0, 0.01, 0.33, 0.5, 0.999, 1.0] {
            assert_eq!(bar(f, 20).chars().count(), 20, "fraction {f}");
        }
        assert_eq!(bar(1.0, 4), "████");
        assert_eq!(bar(0.0, 4), "····");
    }
}
