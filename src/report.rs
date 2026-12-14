//! Terminal report: header, tree of the biggest items, biggest files,
//! cleanup candidates and notes.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anstyle::{AnsiColor, Style};

use crate::hints::HintGroup;
use crate::i18n::Lang;
use crate::platform::{self, DriveKind, VolumeSpace};
use crate::rules::{Rule, Safety};
use crate::scan::{Node, ScanResult};
use crate::util::{bar, format_count, format_size, pad_left, pad_right, truncate_end, truncate_middle, width};

const BOLD: Style = Style::new().bold();
const DIM: Style = Style::new().dimmed();
const HEAD: Style = AnsiColor::Cyan.on_default().bold();
const DIR: Style = AnsiColor::Blue.on_default().bold();
const BAR: Style = AnsiColor::Cyan.on_default();
const WARN: Style = AnsiColor::Yellow.on_default();

/// What to show.
#[derive(Clone, Debug)]
pub struct ReportOptions {
    /// Lines in the tree of biggest items.
    pub lines: usize,
    /// Deepest level shown in the tree (root = 0).
    pub max_depth: Option<usize>,
    /// How many of the biggest files to list.
    pub top_files: usize,
    /// Show cleanup candidates.
    pub hints: bool,
    /// Hide cleanup groups smaller than this.
    pub hint_min: u64,
    /// Terminal width in columns.
    pub width: usize,
}

pub fn safety_label(safety: Safety, lang: Lang) -> &'static str {
    match safety {
        Safety::Safe => lang.pick("SAFE", "안전"),
        Safety::Review => lang.pick("CHECK", "확인"),
        Safety::System => lang.pick("SYSTEM", "시스템"),
    }
}

fn safety_style(safety: Safety) -> Style {
    match safety {
        Safety::Safe => AnsiColor::Green.on_default().bold(),
        Safety::Review => AnsiColor::Yellow.on_default().bold(),
        Safety::System => AnsiColor::Red.on_default().bold(),
    }
}

/// Paths that matched a cleanup rule, to tag them in the tree.
type Marks = HashMap<PathBuf, &'static Rule>;

pub fn print_report(
    out: &mut impl Write,
    result: &ScanResult,
    hints: &[HintGroup],
    opts: &ReportOptions,
    lang: Lang,
) -> io::Result<()> {
    let marks: Marks = hints.iter().flat_map(|g| g.hits.iter().map(move |(p, _)| (p.clone(), g.rule))).collect();
    let volume = platform::volume_space(&result.root_path);
    header(out, result, volume, lang)?;
    tree(out, result, &marks, opts, lang)?;
    if opts.top_files > 0 {
        top_files(out, result, &marks, opts, lang)?;
    }
    if opts.hints {
        cleanup(out, hints, opts, lang)?;
    }
    notes(out, result, volume, lang)
}

fn header(out: &mut impl Write, r: &ScanResult, volume: Option<VolumeSpace>, lang: Lang) -> io::Result<()> {
    writeln!(out)?;
    writeln!(out, "{HEAD}diskhog{HEAD:#}  {BOLD}{}{BOLD:#}", r.root_path.display())?;
    if let Some(v) = volume {
        let used = v.total.saturating_sub(v.free);
        let pct = if v.total > 0 { used as f64 / v.total as f64 } else { 0.0 };
        let (label, text) = match lang {
            Lang::En => (
                "Drive",
                format!(
                    "{} of {} used ({:.0}%) · {} free",
                    format_size(used),
                    format_size(v.total),
                    pct * 100.0,
                    format_size(v.free)
                ),
            ),
            Lang::Ko => (
                "드라이브",
                format!(
                    "{} 중 {} 사용 ({:.0}%) · 여유 {}",
                    format_size(v.total),
                    format_size(used),
                    pct * 100.0,
                    format_size(v.free)
                ),
            ),
        };
        let style = if pct >= 0.9 { WARN } else { BAR };
        writeln!(out, "  {}{text}  {style}{}{style:#}", pad_right(label, 10), bar(pct, 12))?;
    }
    let secs = r.elapsed.as_secs_f64();
    let found = match lang {
        Lang::En => format!(
            "{} in {} files, {} folders · {secs:.1} s",
            format_size(r.tree.size),
            format_count(r.files),
            format_count(r.dirs)
        ),
        Lang::Ko => format!(
            "{} · 파일 {}개 · 폴더 {}개 · {secs:.1}초",
            format_size(r.tree.size),
            format_count(r.files),
            format_count(r.dirs)
        ),
    };
    writeln!(out, "  {}{found}", pad_right(lang.pick("Scanned", "스캔 결과"), 10))?;
    let mode = if r.apparent {
        lang.pick("sizes are apparent (logical) sizes", "크기 = 논리 크기 (--apparent)")
    } else {
        lang.pick(
            "sizes are space used on disk (use --apparent for logical size)",
            "크기 = 실제 디스크 사용량 (논리 크기는 --apparent)",
        )
    };
    writeln!(out, "  {DIM}{mode}{DIM:#}")
}

fn section(out: &mut impl Write, title: &str) -> io::Result<()> {
    writeln!(out)?;
    writeln!(out, "{HEAD}{title}{HEAD:#}")
}

enum Item<'a> {
    Node(&'a Node),
    Loose { size: u64, count: u64 },
}

impl Item<'_> {
    fn size(&self) -> u64 {
        match self {
            Item::Node(n) => n.size,
            Item::Loose { size, .. } => *size,
        }
    }
}

fn items(node: &Node, threshold: u64) -> Vec<Item<'_>> {
    let mut items: Vec<Item> = node.children.iter().take_while(|c| c.size >= threshold).map(Item::Node).collect();
    if node.small_files > 0 && node.small_size >= threshold {
        items.push(Item::Loose { size: node.small_size, count: node.small_files });
        items.sort_by_key(|i| Reverse(i.size()));
    }
    items
}

fn collect_sizes(node: &Node, depth: usize, max_depth: Option<usize>, sizes: &mut Vec<u64>) {
    if max_depth.is_some_and(|d| depth >= d) {
        return;
    }
    if node.small_files > 0 && node.small_size > 0 {
        sizes.push(node.small_size);
    }
    for child in &node.children {
        if child.size == 0 {
            break; // sorted: the rest are empty too
        }
        sizes.push(child.size);
        collect_sizes(child, depth + 1, max_depth, sizes);
    }
}

struct TreeCtx<'a> {
    total: u64,
    threshold: u64,
    budget: usize,
    marks: &'a Marks,
    opts: &'a ReportOptions,
    lang: Lang,
}

fn tree(out: &mut impl Write, r: &ScanResult, marks: &Marks, opts: &ReportOptions, lang: Lang) -> io::Result<()> {
    let title = match lang {
        Lang::En => format!("Biggest items (top {})", opts.lines),
        Lang::Ko => format!("용량 큰 항목 (상위 {}개)", opts.lines),
    };
    section(out, &title)?;
    let mut sizes = Vec::new();
    collect_sizes(&r.tree, 0, opts.max_depth, &mut sizes);
    let threshold = if opts.lines == 0 {
        u64::MAX
    } else if sizes.len() > opts.lines {
        let (_, nth, _) = sizes.select_nth_unstable_by(opts.lines - 1, |a, b| b.cmp(a));
        (*nth).max(1)
    } else {
        1
    };
    let mut ctx = TreeCtx { total: r.tree.size.max(1), threshold, budget: opts.lines, marks, opts, lang };
    tree_line(out, &ctx, r.tree.size, "", &r.tree.name, DIR, marks.get(&r.root_path).copied())?;
    let mut path = r.root_path.clone();
    children(out, &r.tree, &mut path, "", 1, &mut ctx)
}

fn children(
    out: &mut impl Write,
    node: &Node,
    path: &mut PathBuf,
    prefix: &str,
    depth: usize,
    ctx: &mut TreeCtx,
) -> io::Result<()> {
    if ctx.opts.max_depth.is_some_and(|d| depth > d) {
        return Ok(());
    }
    let list = items(node, ctx.threshold);
    let n = list.len();
    for (i, item) in list.into_iter().enumerate() {
        if ctx.budget == 0 {
            return Ok(());
        }
        ctx.budget -= 1;
        let last = i + 1 == n;
        let branch = format!("{prefix}{}", if last { "└─ " } else { "├─ " });
        let deeper = format!("{prefix}{}", if last { "   " } else { "│  " });
        match item {
            Item::Node(child) => {
                path.push(&*child.name);
                let style = if child.is_dir() { DIR } else { Style::new() };
                tree_line(out, ctx, child.size, &branch, &child.name, style, ctx.marks.get(path.as_path()).copied())?;
                if child.is_dir() {
                    children(out, child, path, &deeper, depth + 1, ctx)?;
                }
                path.pop();
            }
            Item::Loose { size, count } => {
                let label = match ctx.lang {
                    Lang::En => format!("[{} smaller files]", format_count(count)),
                    Lang::Ko => format!("[작은 파일 {}개]", format_count(count)),
                };
                tree_line(out, ctx, size, &branch, &label, DIM, None)?;
            }
        }
    }
    Ok(())
}

/// The `◀ SAFE · Temporary files` marker after a name, and its colour.
fn tag(rule: &Rule, lang: Lang) -> (String, Style) {
    let text = format!("◀ {} · {}", safety_label(rule.safety, lang), lang.pick(rule.title[0], rule.title[1]));
    (text, safety_style(rule.safety))
}

/// Fit a name and an optional tag into `room` columns. The name wins; the
/// tag is cut at its end, the name in its middle (so extensions stay).
fn fit(name: &str, tag: Option<&str>, room: usize) -> (String, String) {
    let Some(tag) = tag else {
        return (truncate_middle(name, room.max(12)), String::new());
    };
    let tag_room = room.saturating_sub(width(name) + 1);
    if tag_room >= width(tag).min(16) {
        return (name.to_string(), format!(" {}", truncate_end(tag, tag_room)));
    }
    let tag = truncate_end(tag, (room / 2).max(12));
    (truncate_middle(name, room.saturating_sub(width(&tag) + 1).max(12)), format!(" {tag}"))
}

fn tree_line(
    out: &mut impl Write,
    ctx: &TreeCtx,
    size: u64,
    branch: &str,
    name: &str,
    style: Style,
    mark: Option<&Rule>,
) -> io::Result<()> {
    let share = size as f64 / ctx.total as f64;
    let size_s = pad_left(&format_size(size), 8);
    let pct_s = pad_left(&format!("{:.0}%", share * 100.0), 4);
    const FIXED: usize = 8 + 2 + 4 + 2 + 10 + 2;
    let room = ctx.opts.width.saturating_sub(FIXED + width(branch));
    let (tag_text, tag_style) = mark.map(|rule| tag(rule, ctx.lang)).unzip();
    let tag_style = tag_style.unwrap_or_default();
    let (name_s, tag_s) = fit(name, tag_text.as_deref(), room);
    writeln!(
        out,
        "{size_s}  {DIM}{pct_s}{DIM:#}  {BAR}{}{BAR:#}  {DIM}{branch}{DIM:#}{style}{name_s}{style:#}{tag_style}{tag_s}{tag_style:#}",
        bar(share, 10)
    )
}

fn top_files(out: &mut impl Write, r: &ScanResult, marks: &Marks, opts: &ReportOptions, lang: Lang) -> io::Result<()> {
    let mut heap: BinaryHeap<Reverse<(u64, PathBuf)>> = BinaryHeap::new();
    r.tree.walk(&r.root_path, &mut |node, path, _| {
        if node.is_dir() {
            return;
        }
        if heap.len() < opts.top_files {
            heap.push(Reverse((node.size, path.to_path_buf())));
        } else if heap.peek().is_some_and(|Reverse((min, _))| node.size > *min) {
            heap.pop();
            heap.push(Reverse((node.size, path.to_path_buf())));
        }
    });
    if heap.is_empty() {
        return Ok(());
    }
    let mut files: Vec<(u64, PathBuf)> = heap.into_iter().map(|Reverse(x)| x).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let title = match lang {
        Lang::En => format!("Biggest files (top {})", files.len()),
        Lang::Ko => format!("가장 큰 파일 (상위 {}개)", files.len()),
    };
    section(out, &title)?;
    for (size, path) in &files {
        let room = opts.width.saturating_sub(8 + 2);
        let (tag_text, tag_style) = marks.get(path).map(|rule| tag(rule, lang)).unzip();
        let tag_style = tag_style.unwrap_or_default();
        let (shown, tag_s) = fit(&path.display().to_string(), tag_text.as_deref(), room);
        writeln!(out, "{}  {shown}{tag_style}{tag_s}{tag_style:#}", pad_left(&format_size(*size), 8))?;
    }
    Ok(())
}

/// Greedy word wrap by display width.
fn wrap(text: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(20);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && width(&line) + 1 + width(word) > cols {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn cleanup(out: &mut impl Write, hints: &[HintGroup], opts: &ReportOptions, lang: Lang) -> io::Result<()> {
    let shown: Vec<&HintGroup> = hints.iter().filter(|g| g.total >= opts.hint_min).collect();
    section(out, lang.pick("Cleanup candidates (known space hogs)", "정리 후보 (용량을 많이 쓰는 걸로 알려진 항목)"))?;
    if shown.is_empty() {
        let none = match lang {
            Lang::En => format!("  Nothing known above {} was found.", format_size(opts.hint_min)),
            Lang::Ko => format!("  {} 넘는 알려진 항목은 없어요.", format_size(opts.hint_min)),
        };
        return writeln!(out, "{DIM}{none}{DIM:#}");
    }
    let indent = 18;
    for g in &shown {
        let style = safety_style(g.rule.safety);
        let label = pad_right(&format!("[{}]", safety_label(g.rule.safety, lang)), 8);
        writeln!(
            out,
            "  {style}{label}{style:#}{BOLD}{}{BOLD:#}  {BOLD}{}{BOLD:#}",
            pad_left(&format_size(g.total), 8),
            lang.pick(g.rule.title[0], g.rule.title[1])
        )?;
        let path_room = opts.width.saturating_sub(indent + 10);
        let shown_paths: Vec<(String, u64)> = g
            .hits
            .iter()
            .take(3)
            .map(|(path, size)| (truncate_middle(&path.display().to_string(), path_room), *size))
            .collect();
        let column = shown_paths.iter().map(|(p, _)| width(p)).max().unwrap_or(0);
        for (p, size) in &shown_paths {
            writeln!(
                out,
                "{}{DIM}{}  {}{DIM:#}",
                " ".repeat(indent),
                pad_right(p, column),
                pad_left(&format_size(*size), 8)
            )?;
        }
        if g.hits.len() > 3 {
            let more = match lang {
                Lang::En => format!("… and {} more places", g.hits.len() - 3),
                Lang::Ko => format!("… 외 {}곳", g.hits.len() - 3),
            };
            writeln!(out, "{}{DIM}{more}{DIM:#}", " ".repeat(indent))?;
        }
        let advice = lang.pick(g.rule.advice[0], g.rule.advice[1]);
        for (i, line) in wrap(advice, opts.width.saturating_sub(indent + 2)).iter().enumerate() {
            let arrow = if i == 0 { "→ " } else { "  " };
            writeln!(out, "{}{arrow}{line}", " ".repeat(indent))?;
        }
    }
    let safe: u64 = shown.iter().filter(|g| g.rule.safety == Safety::Safe).map(|g| g.total).sum();
    if safe > 0 {
        writeln!(out)?;
        let text = match lang {
            Lang::En => format!("  [SAFE] items alone add up to about {}.", format_size(safe)),
            Lang::Ko => format!("  [안전] 항목만 정리해도 약 {} 확보할 수 있어요.", format_size(safe)),
        };
        writeln!(out, "{BOLD}{text}{BOLD:#}")?;
    }
    let note = lang.pick(
        "  diskhog never deletes anything. Read each hint before you clean up.",
        "  diskhog는 아무것도 지우지 않아요. 정리 전에 각 안내를 꼭 읽어 보세요.",
    );
    writeln!(out, "{DIM}{note}{DIM:#}")
}

fn notes(out: &mut impl Write, r: &ScanResult, volume: Option<VolumeSpace>, lang: Lang) -> io::Result<()> {
    let mut lines: Vec<(Style, String)> = Vec::new();

    if r.errors > 0 {
        let text = match lang {
            Lang::En => format!(
                "! {} items could not be read (no permission). Run as administrator for a fuller picture.",
                format_count(r.errors)
            ),
            Lang::Ko => format!(
                "! 권한이 없어 {}개 항목을 읽지 못했어요. 관리자 권한으로 실행하면 더 정확해요.",
                format_count(r.errors)
            ),
        };
        lines.push((WARN, text));
        for e in r.error_samples.iter().take(3) {
            lines.push((DIM, format!("    {} ({:?})", e.path.display(), e.kind)));
        }
    }
    let is_volume_root = r.root_path.parent().is_none();
    if let (true, Some(v)) = (is_volume_root, volume) {
        let used = v.total.saturating_sub(v.free);
        let missing = used.saturating_sub(r.tree.size);
        if !r.apparent && used > 0 && missing as f64 / used as f64 > 0.03 {
            let text = match lang {
                Lang::En => format!(
                    "? The drive uses {} but only {} was found. The rest is in places that could not be read (e.g. System Restore points) or file system metadata.",
                    format_size(used),
                    format_size(r.tree.size)
                ),
                Lang::Ko => format!(
                    "? 드라이브 사용량은 {}인데 {}만 찾았어요. 나머지 {}는 읽을 수 없는 곳(시스템 복원 지점 등)이나 파일 시스템 메타데이터예요.",
                    format_size(used),
                    format_size(r.tree.size),
                    format_size(missing)
                ),
            };
            lines.push((WARN, text));
        }
    }
    if r.cloud_files > 0 {
        let text = match lang {
            Lang::En => format!(
                "i {} online-only cloud files ({}) were not counted: they don't use this disk.",
                format_count(r.cloud_files),
                format_size(r.cloud_bytes)
            ),
            Lang::Ko => format!(
                "i 온라인 전용 클라우드 파일 {}개({})는 디스크를 쓰지 않아서 계산에서 뺐어요.",
                format_count(r.cloud_files),
                format_size(r.cloud_bytes)
            ),
        };
        lines.push((DIM, text));
    }
    if r.links_skipped > 0 {
        let text = match lang {
            Lang::En => format!(
                "i {} symlinks/junctions were not followed, to avoid counting data twice.",
                format_count(r.links_skipped)
            ),
            Lang::Ko => format!(
                "i 중복 계산을 막으려고 바로가기 링크(심볼릭 링크·정션) {}개는 따라가지 않았어요.",
                format_count(r.links_skipped)
            ),
        };
        lines.push((DIM, text));
    }
    if r.mounts_skipped > 0 {
        let text = match lang {
            Lang::En => {
                format!("i {} other file systems were skipped (use --cross-fs to include them).", r.mounts_skipped)
            }
            Lang::Ko => format!("i 다른 파일 시스템 {}개는 건너뛰었어요 (--cross-fs 로 포함).", r.mounts_skipped),
        };
        lines.push((DIM, text));
    }
    if lines.is_empty() {
        return Ok(());
    }
    writeln!(out)?;
    for (style, text) in lines {
        writeln!(out, "{style}{text}{style:#}")?;
    }
    Ok(())
}

/// The `--drives` overview.
pub fn print_drives(out: &mut impl Write, lang: Lang, cols: usize) -> io::Result<()> {
    section(out, lang.pick("Drives", "드라이브"))?;
    for d in platform::list_drives() {
        let kind = match d.kind {
            DriveKind::Fixed => lang.pick("local", "로컬"),
            DriveKind::Removable => lang.pick("removable", "이동식"),
            DriveKind::Network => lang.pick("network", "네트워크"),
            DriveKind::Optical => lang.pick("optical", "광학"),
            DriveKind::RamDisk => lang.pick("RAM disk", "램디스크"),
            DriveKind::Unknown => lang.pick("other", "기타"),
        };
        let Some(v) = d.space else {
            writeln!(
                out,
                "  {}{DIM}{}  {}{DIM:#}",
                pad_right(&d.root, 6),
                pad_right(kind, 8),
                lang.pick("not ready", "사용 불가")
            )?;
            continue;
        };
        let used = v.total.saturating_sub(v.free);
        let pct = if v.total > 0 { used as f64 / v.total as f64 } else { 0.0 };
        let style = if pct >= 0.9 { WARN } else { BAR };
        let text = match lang {
            Lang::En => format!("{} used of {}, {} free", format_size(used), format_size(v.total), format_size(v.free)),
            Lang::Ko => {
                format!("{} 중 {} 사용 · 여유 {}", format_size(v.total), format_size(used), format_size(v.free))
            }
        };
        let bar_cols = if cols >= 100 { 20 } else { 10 };
        writeln!(
            out,
            "  {BOLD}{}{BOLD:#}{}  {style}{}{style:#} {}  {text}",
            pad_right(&d.root, 6),
            pad_right(kind, 8),
            bar(pct, bar_cols),
            pad_left(&format!("{:.0}%", pct * 100.0), 4)
        )?;
    }
    Ok(())
}

/// Shorthand used by `main` for an error before any report exists.
pub fn error_line(out: &mut impl Write, path: &Path, err: &io::Error, lang: Lang) -> io::Result<()> {
    let style = AnsiColor::Red.on_default().bold();
    let label = lang.pick("error", "오류");
    writeln!(out, "{style}{label}{style:#}: {}: {err}", path.display())
}

#[cfg(test)]
mod tests {
    use super::wrap;
    use crate::util::width;

    #[test]
    fn wrap_keeps_lines_within_width() {
        let text = "설정 > 시스템 > 저장소 > 임시 파일, 또는 Win+R > %temp% 폴더 안 내용을 지우세요 (사용 중인 파일은 건너뛰기).";
        for line in wrap(text, 30) {
            assert!(width(&line) <= 30, "{line:?}");
        }
        assert_eq!(wrap("one two", 80), vec!["one two".to_string()]);
    }
}
