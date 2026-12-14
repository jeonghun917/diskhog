use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use clap::Parser;

use diskhog::hints;
use diskhog::i18n::Lang;
use diskhog::report::{self, ReportOptions};
use diskhog::scan::{self, Progress, ScanOptions};
use diskhog::util::{format_count, format_size, parse_size, width};

/// Find out what is eating your disk space. Read-only: nothing is ever deleted.
#[derive(Parser, Debug)]
#[command(name = "diskhog", version, about, after_help = EXAMPLES)]
struct Cli {
    /// Folder or drive to scan, e.g. `C:` or `D:\Games` [default: current folder]
    path: Option<PathBuf>,

    /// Lines in the tree of biggest items
    #[arg(short = 'n', long, default_value_t = 30)]
    lines: usize,

    /// Deepest folder level shown in the tree
    #[arg(short, long)]
    depth: Option<usize>,

    /// How many of the biggest files to list (0 to hide)
    #[arg(short = 'f', long = "files", default_value_t = 15)]
    top_files: usize,

    /// Measure apparent (logical) size instead of space used on disk
    #[arg(long)]
    apparent: bool,

    /// Don't show cleanup candidates
    #[arg(long)]
    no_hints: bool,

    /// Hide cleanup candidates smaller than this
    #[arg(long, default_value = "100MB", value_parser = parse_size)]
    hint_min: u64,

    /// Files at least this big are listed on their own in the tree
    #[arg(long, default_value = "1MB", value_parser = parse_size)]
    min_file: u64,

    /// Show all drives with their free space, then exit
    #[arg(long)]
    drives: bool,

    /// Output language: en or ko [default: from the system]
    #[arg(long, value_parser = parse_lang)]
    lang: Option<Lang>,

    /// Number of scanning threads [default: number of CPUs]
    #[arg(short = 'j', long)]
    threads: Option<usize>,

    /// Unix: also scan other file systems mounted inside the path
    #[arg(long)]
    cross_fs: bool,

    /// Don't show the live progress line
    #[arg(long)]
    no_progress: bool,
}

const EXAMPLES: &str = "Examples:
  diskhog C:                 scan the whole C: drive
  diskhog C:\\Users -n 50     show 50 lines of the biggest items
  diskhog . --depth 2        only two folder levels deep
  diskhog --drives           free space of every drive
  diskhog --lang ko          Korean output";

fn parse_lang(s: &str) -> Result<Lang, String> {
    Lang::parse(s).ok_or_else(|| format!("unknown language {s:?} (use en or ko)"))
}

fn terminal_width() -> usize {
    terminal_size::terminal_size().map(|(w, _)| usize::from(w.0)).unwrap_or(100).clamp(60, 200)
}

/// Print scan progress on stderr until `done` is set.
fn show_progress(progress: &Progress, done: &AtomicBool, lang: Lang) {
    let mut err = io::stderr();
    let spinner = ['|', '/', '-', '\\'];
    let mut tick = 0usize;
    let mut last_width = 0usize;
    while !done.load(Relaxed) {
        let files = format_count(progress.files.load(Relaxed));
        let bytes = format_size(progress.bytes.load(Relaxed));
        let dirs = format_count(progress.dirs.load(Relaxed));
        let spin = spinner[tick % spinner.len()];
        let line = match lang {
            Lang::En => format!("{spin} scanning... {files} files, {dirs} folders, {bytes}"),
            Lang::Ko => format!("{spin} 스캔 중... 파일 {files}개, 폴더 {dirs}개, {bytes}"),
        };
        // Pad with spaces instead of ANSI "clear line" so any console works.
        let w = width(&line);
        let _ = write!(err, "\r{line}{}", " ".repeat(last_width.saturating_sub(w)));
        let _ = err.flush();
        last_width = w;
        tick += 1;
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = write!(err, "\r{}\r", " ".repeat(last_width));
    let _ = err.flush();
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let lang = cli.lang.unwrap_or_else(Lang::detect);
    let width = terminal_width();
    let mut out = anstream::stdout().lock();

    if cli.drives {
        return finish(report::print_drives(&mut out, lang, width).and_then(|_| writeln!(out)));
    }

    let mut pool = rayon::ThreadPoolBuilder::new().stack_size(8 << 20);
    if let Some(n) = cli.threads {
        pool = pool.num_threads(n.max(1));
    }
    // Only fails if a global pool already exists, which cannot happen here.
    let _ = pool.build_global();

    let path = cli.path.clone().unwrap_or_else(|| PathBuf::from("."));
    let opts =
        ScanOptions { apparent: cli.apparent, keep_file_min: cli.min_file.max(1), cross_filesystems: cli.cross_fs };
    let progress = Progress::default();
    let done = AtomicBool::new(false);
    let live = !cli.no_progress && io::stderr().is_terminal();

    let result = std::thread::scope(|s| {
        if live {
            s.spawn(|| show_progress(&progress, &done, lang));
        }
        let result = scan::scan(&path, &opts, &progress);
        done.store(true, Relaxed);
        result
    });

    let result = match result {
        Ok(result) => result,
        Err(err) => {
            let mut stderr = anstream::stderr().lock();
            let _ = report::error_line(&mut stderr, &path, &err, lang);
            return ExitCode::from(2);
        }
    };

    let hints = if cli.no_hints { Vec::new() } else { hints::find(&result, cli.hint_min.min(1 << 20)) };
    let report_opts = ReportOptions {
        lines: cli.lines,
        max_depth: cli.depth,
        top_files: cli.top_files,
        hints: !cli.no_hints,
        hint_min: cli.hint_min,
        width,
    };
    finish(report::print_report(&mut out, &result, &hints, &report_opts, lang).and_then(|_| writeln!(out)))
}

/// A closed pipe (`diskhog | head`) is not an error.
fn finish(res: io::Result<()>) -> ExitCode {
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("diskhog: {e}");
            ExitCode::FAILURE
        }
    }
}
