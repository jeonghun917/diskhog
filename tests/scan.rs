use std::fs;
use std::path::Path;

use diskhog::hints;
use diskhog::i18n::Lang;
use diskhog::report::{self, ReportOptions};
use diskhog::scan::{Kind, Progress, ScanOptions, ScanResult, scan};

const MIB: u64 = 1024 * 1024;

fn write(path: &Path, len: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; len as usize]).unwrap();
}

/// A temp folder for hint tests. On Windows the system temp folder is inside
/// `AppData`, where rules for user projects deliberately ignore matches, so
/// these tests use the user profile instead.
fn user_tempdir() -> tempfile::TempDir {
    let base = if cfg!(windows) { std::env::var_os("USERPROFILE").map(std::path::PathBuf::from) } else { None };
    let base = base.unwrap_or_else(std::env::temp_dir);
    tempfile::Builder::new().prefix("diskhog-test-").tempdir_in(base).unwrap()
}

fn apparent() -> ScanOptions {
    ScanOptions { apparent: true, ..ScanOptions::default() }
}

fn run(root: &Path, opts: &ScanOptions) -> ScanResult {
    scan(root, opts, &Progress::default()).expect("scan failed")
}

#[test]
fn apparent_sizes_add_up_and_big_files_get_nodes() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("a/small.bin"), 3000);
    write(&dir.path().join("a/b/big.bin"), 2 * MIB);
    write(&dir.path().join("c.txt"), 10);

    let r = run(dir.path(), &apparent());
    assert_eq!(r.tree.size, 3000 + 2 * MIB + 10);
    assert_eq!(r.files, 3);
    assert_eq!(r.dirs, 3); // root, a, a/b
    assert_eq!(r.errors, 0);

    // Root: the folder "a" (big) first; c.txt is a small file of the root.
    let a = &r.tree.children[0];
    assert_eq!(&*a.name, "a");
    assert_eq!(a.size, 3000 + 2 * MIB);
    assert_eq!(r.tree.small_files, 1);
    assert_eq!(r.tree.small_size, 10);

    // a: "b" holds the big file as its own node; small.bin is only counted.
    let b = a.children.iter().find(|c| &*c.name == "b").unwrap();
    assert_eq!(b.children.len(), 1);
    assert_eq!(b.children[0].kind, Kind::File);
    assert_eq!(&*b.children[0].name, "big.bin");
    assert_eq!(a.small_files, 1);
    assert_eq!(a.small_size, 3000);
}

#[test]
fn children_are_sorted_biggest_first() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("x/f"), 100);
    write(&dir.path().join("y/f"), 300);
    write(&dir.path().join("z/f"), 200);
    let r = run(dir.path(), &apparent());
    let names: Vec<&str> = r.tree.children.iter().map(|c| &*c.name).collect();
    assert_eq!(names, ["y", "z", "x"]);
}

#[test]
fn on_disk_size_is_never_below_the_allocation() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("one"), 3000);
    write(&dir.path().join("two"), 5000);
    let r = run(dir.path(), &ScanOptions::default());
    assert!(r.tree.size >= 8000, "on-disk {} < apparent", r.tree.size);
    #[cfg(windows)]
    {
        let cluster = diskhog::platform::cluster_size(dir.path());
        let expected = 3000u64.div_ceil(cluster) * cluster + 5000u64.div_ceil(cluster) * cluster;
        assert_eq!(r.tree.size, expected);
    }
}

#[test]
fn missing_paths_and_files_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    assert!(scan(&dir.path().join("nope"), &apparent(), &Progress::default()).is_err());
    write(&dir.path().join("file.txt"), 1);
    let err = scan(&dir.path().join("file.txt"), &apparent(), &Progress::default()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[cfg(windows)]
#[test]
fn junctions_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("real/data.bin"), 5000);
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J", "link", "real"])
        .current_dir(dir.path())
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "could not create a junction");
    assert!(dir.path().join("link/data.bin").exists());

    let r = run(dir.path(), &apparent());
    assert_eq!(r.tree.size, 5000, "junction target counted twice");
    assert_eq!(r.links_skipped, 1);
}

#[cfg(windows)]
#[test]
fn bare_drive_letter_means_drive_root() {
    let root = diskhog::scan::normalize_root(Path::new("c:")).unwrap();
    assert_eq!(root, Path::new("C:\\"));
}

#[test]
fn node_modules_are_found_once_even_when_nested() {
    let dir = user_tempdir();
    write(&dir.path().join("web/package.json"), 100);
    write(&dir.path().join("web/node_modules/a/package.json"), 100);
    write(&dir.path().join("web/node_modules/a/index.js"), 2 * MIB);
    write(&dir.path().join("web/node_modules/a/node_modules/b/index.js"), 2 * MIB - 100);
    write(&dir.path().join("web/src/app.js"), 100);

    let r = run(dir.path(), &apparent());
    let groups = hints::find(&r, 0);
    let g = groups.iter().find(|g| g.rule.id == "node-modules").expect("node_modules not found");
    assert_eq!(g.hits.len(), 1, "nested node_modules counted separately: {:?}", g.hits);
    assert_eq!(g.total, 4 * MIB);
    assert!(g.hits[0].0.ends_with("web/node_modules"));
}

#[test]
fn node_modules_of_apps_and_non_projects_are_left_alone() {
    let dir = user_tempdir();
    // An app's own dependencies inside a .cache folder: excluded.
    write(&dir.path().join(".cache/tool/package.json"), 100);
    write(&dir.path().join(".cache/tool/node_modules/x/big.js"), 2 * MIB);
    // A node_modules with no package.json next to it: not a project.
    write(&dir.path().join("loose/node_modules/y/big.js"), 2 * MIB);

    let r = run(dir.path(), &apparent());
    let groups = hints::find(&r, 0);
    assert!(groups.iter().all(|g| g.rule.id != "node-modules"), "{groups:?}");
}

#[test]
fn rust_target_needs_a_cargo_toml_next_to_it() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("crate/Cargo.toml"), 10);
    write(&dir.path().join("crate/target/debug/app.exe"), 2 * MIB);
    write(&dir.path().join("other/target/stuff.bin"), 2 * MIB);

    let r = run(dir.path(), &apparent());
    let groups = hints::find(&r, 0);
    let g = groups.iter().find(|g| g.rule.id == "rust-target").expect("target not found");
    assert_eq!(g.hits.len(), 1);
    assert!(g.hits[0].0.ends_with("crate/target"));
}

#[test]
fn virtual_disk_files_are_flagged() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("vm/ext4.vhdx"), 3 * MIB);
    let r = run(dir.path(), &apparent());
    let groups = hints::find(&r, 0);
    assert!(groups.iter().any(|g| g.rule.id == "virtual-disks" && g.total == 3 * MIB));
}

#[test]
fn report_renders_in_both_languages_and_narrow_terminals() {
    let dir = user_tempdir();
    write(&dir.path().join("프로젝트/package.json"), 100);
    write(&dir.path().join("프로젝트/node_modules/pkg/big.js"), 3 * MIB);
    write(&dir.path().join("사진/여행/아주아주아주아주아주아주아주아주아주아주긴파일이름.jpg"), 2 * MIB);
    for i in 0..50 {
        write(&dir.path().join(format!("logs/{i}.log")), 1000);
    }
    let r = run(dir.path(), &apparent());
    let groups = hints::find(&r, 0);

    for (lang, expect) in [(Lang::Ko, "정리 후보"), (Lang::En, "Cleanup candidates")] {
        for width in [60, 100, 200] {
            let opts = ReportOptions { lines: 20, max_depth: None, top_files: 5, hints: true, hint_min: 0, width };
            let mut buf = Vec::new();
            report::print_report(&mut buf, &r, &groups, &opts, lang).unwrap();
            let text = String::from_utf8(buf).unwrap();
            assert!(text.contains(expect), "{lang:?} report misses {expect:?}:\n{text}");
            assert!(text.contains("node_modules"));
            assert!(text.contains("big.js") || text.contains("…"));
        }
    }
}
