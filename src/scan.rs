//! Parallel, read-only directory scanner.
//!
//! The scan builds a tree of every directory. Files at least
//! [`ScanOptions::keep_file_min`] big are kept as their own nodes; smaller
//! files are only counted into their directory, which keeps memory low on
//! drives with millions of files.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
}

/// One directory or (big) file in the scanned tree.
#[derive(Clone, Debug)]
pub struct Node {
    pub name: Box<str>,
    pub kind: Kind,
    /// Total size: on-disk bytes, or apparent bytes with `--apparent`.
    pub size: u64,
    /// Number of files in this subtree.
    pub files: u64,
    /// Logical bytes of cloud-only (online-only) files in this subtree.
    /// They are listed in the folder but are not stored on this disk.
    pub cloud: u64,
    /// For directories: total size of the files directly inside that were
    /// too small to get their own node.
    pub small_size: u64,
    /// For directories: how many such small files there are.
    pub small_files: u64,
    /// Children sorted by size, biggest first.
    pub children: Vec<Node>,
}

impl Node {
    fn dir(name: Box<str>) -> Node {
        Node { name, kind: Kind::Dir, size: 0, files: 0, cloud: 0, small_size: 0, small_files: 0, children: Vec::new() }
    }

    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }

    /// Visit every node depth-first with its full path.
    pub fn walk<'a>(&'a self, path: &Path, f: &mut impl FnMut(&'a Node, &Path, usize)) {
        fn go<'a>(node: &'a Node, path: &mut PathBuf, depth: usize, f: &mut impl FnMut(&'a Node, &Path, usize)) {
            f(node, path, depth);
            for child in &node.children {
                path.push(&*child.name);
                go(child, path, depth + 1, f);
                path.pop();
            }
        }
        let mut buf = path.to_path_buf();
        go(self, &mut buf, 0, f);
    }
}

#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Measure apparent (logical) size instead of size on disk.
    pub apparent: bool,
    /// Files at least this big become their own node in the tree.
    pub keep_file_min: u64,
    /// Unix: also descend into other file systems mounted below the root.
    pub cross_filesystems: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions { apparent: false, keep_file_min: 1024 * 1024, cross_filesystems: false }
    }
}

/// Live counters, readable from another thread while the scan runs.
#[derive(Debug, Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
    pub errors: AtomicU64,
    pub links_skipped: AtomicU64,
    pub cloud_files: AtomicU64,
    pub cloud_bytes: AtomicU64,
    pub mounts_skipped: AtomicU64,
}

/// A directory or entry that could not be read.
#[derive(Clone, Debug)]
pub struct ScanError {
    pub path: PathBuf,
    pub kind: io::ErrorKind,
}

#[derive(Debug)]
pub struct ScanResult {
    pub root_path: PathBuf,
    pub tree: Node,
    pub apparent: bool,
    pub files: u64,
    pub dirs: u64,
    pub errors: u64,
    pub error_samples: Vec<ScanError>,
    pub links_skipped: u64,
    pub cloud_files: u64,
    pub cloud_bytes: u64,
    pub mounts_skipped: u64,
    pub elapsed: Duration,
}

const MAX_ERROR_SAMPLES: usize = 20;

struct Ctx<'a> {
    opts: &'a ScanOptions,
    progress: &'a Progress,
    cluster: u64,
    root_dev: Option<u64>,
    seen_hardlinks: Mutex<HashSet<(u64, u64)>>,
    error_samples: Mutex<Vec<ScanError>>,
}

impl Ctx<'_> {
    fn error(&self, path: &Path, err: &io::Error) {
        self.progress.errors.fetch_add(1, Relaxed);
        let mut samples = self.error_samples.lock().unwrap_or_else(|e| e.into_inner());
        if samples.len() < MAX_ERROR_SAMPLES {
            samples.push(ScanError { path: path.to_path_buf(), kind: err.kind() });
        }
    }
}

/// Turn what the user typed into an absolute directory path.
/// A bare drive such as `C:` means the root of that drive.
pub fn normalize_root(input: &Path) -> io::Result<PathBuf> {
    let s = input.as_os_str().to_string_lossy();
    let bytes = s.as_bytes();
    if cfg!(windows) && bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Ok(PathBuf::from(format!("{}:\\", s.to_ascii_uppercase().trim_end_matches(':'))));
    }
    std::path::absolute(input)
}

fn name_of(name: &OsStr) -> Box<str> {
    name.to_string_lossy().into()
}

/// Scan `root` and everything below it. Never modifies anything.
pub fn scan(root: &Path, opts: &ScanOptions, progress: &Progress) -> io::Result<ScanResult> {
    let started = Instant::now();
    let root = normalize_root(root)?;
    let meta = fs::metadata(&root)?;
    if !meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a directory", root.display())));
    }
    let ctx = Ctx {
        opts,
        progress,
        cluster: if opts.apparent { 1 } else { platform::cluster_size(&root) },
        root_dev: if opts.cross_filesystems { None } else { platform::device_id(&meta) },
        seen_hardlinks: Mutex::new(HashSet::new()),
        error_samples: Mutex::new(Vec::new()),
    };

    let mut tree = scan_dir(&root, root.to_string_lossy().into(), &ctx);
    tree.name = root.to_string_lossy().into();

    let error_samples = ctx.error_samples.into_inner().unwrap_or_else(|e| e.into_inner());
    Ok(ScanResult {
        root_path: root,
        tree,
        apparent: opts.apparent,
        files: progress.files.load(Relaxed),
        dirs: progress.dirs.load(Relaxed),
        errors: progress.errors.load(Relaxed),
        error_samples,
        links_skipped: progress.links_skipped.load(Relaxed),
        cloud_files: progress.cloud_files.load(Relaxed),
        cloud_bytes: progress.cloud_bytes.load(Relaxed),
        mounts_skipped: progress.mounts_skipped.load(Relaxed),
        elapsed: started.elapsed(),
    })
}

fn scan_dir(path: &Path, name: Box<str>, ctx: &Ctx) -> Node {
    ctx.progress.dirs.fetch_add(1, Relaxed);
    let mut node = Node::dir(name);
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(err) => {
            ctx.error(path, &err);
            return node;
        }
    };

    let mut subdirs: Vec<(PathBuf, Box<str>)> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                ctx.error(path, &err);
                continue;
            }
        };
        let file_type = match entry.file_type() {
            Ok(t) => t,
            Err(err) => {
                ctx.error(&entry.path(), &err);
                continue;
            }
        };
        // Symlinks and junctions are never followed: following them would
        // count the same data twice or loop forever.
        if file_type.is_symlink() {
            ctx.progress.links_skipped.fetch_add(1, Relaxed);
            continue;
        }
        if file_type.is_dir() {
            if let Some(root_dev) = ctx.root_dev {
                match entry.metadata() {
                    Ok(md) if platform::device_id(&md).is_some_and(|dev| dev != root_dev) => {
                        ctx.progress.mounts_skipped.fetch_add(1, Relaxed);
                        continue;
                    }
                    _ => {}
                }
            }
            subdirs.push((entry.path(), name_of(&entry.file_name())));
            continue;
        }

        let md = match entry.metadata() {
            Ok(md) => md,
            Err(err) => {
                ctx.error(&entry.path(), &err);
                continue;
            }
        };
        if let Some(key) = platform::hardlink_key(&md) {
            let mut seen = ctx.seen_hardlinks.lock().unwrap_or_else(|e| e.into_inner());
            if !seen.insert(key) {
                continue; // another link to this file was already counted
            }
        }
        let sizes = platform::file_sizes(&md, ctx.cluster, || entry.path());
        let size = if ctx.opts.apparent { sizes.apparent } else { sizes.on_disk };
        let cloud = if sizes.cloud_only { sizes.apparent } else { 0 };
        if sizes.cloud_only {
            ctx.progress.cloud_files.fetch_add(1, Relaxed);
            ctx.progress.cloud_bytes.fetch_add(sizes.apparent, Relaxed);
        }
        ctx.progress.files.fetch_add(1, Relaxed);
        ctx.progress.bytes.fetch_add(size, Relaxed);

        node.files += 1;
        node.size += size;
        node.cloud += cloud;
        if size >= ctx.opts.keep_file_min {
            node.children.push(Node {
                name: name_of(&entry.file_name()),
                kind: Kind::File,
                size,
                files: 1,
                cloud,
                small_size: 0,
                small_files: 0,
                children: Vec::new(),
            });
        } else {
            node.small_size += size;
            node.small_files += 1;
        }
    }

    let child_dirs: Vec<Node> = subdirs.into_par_iter().map(|(p, n)| scan_dir(&p, n, ctx)).collect();
    for child in &child_dirs {
        node.size += child.size;
        node.files += child.files;
        node.cloud += child.cloud;
    }
    node.children.extend(child_dirs);
    node.children.sort_unstable_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    node.children.shrink_to_fit();
    node
}
