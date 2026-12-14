//! Match the scanned tree against the known space hogs in [`crate::rules`].

use std::cmp::Reverse;
use std::path::{Component, Path, PathBuf};

use crate::rules::{Check, RULES, Rule, Target};
use crate::scan::{Node, ScanResult};

/// Everything one rule matched.
#[derive(Debug)]
pub struct HintGroup {
    pub rule: &'static Rule,
    pub total: u64,
    /// Matched paths with their sizes, biggest first.
    pub hits: Vec<(PathBuf, u64)>,
}

struct Pattern {
    anchored: bool,
    comps: Vec<String>,
}

impl Pattern {
    fn new(pattern: &str) -> Pattern {
        let (anchored, rest) = if let Some(rest) = pattern.strip_prefix("**/") {
            (false, rest)
        } else if let Some(rest) = pattern.strip_prefix('/') {
            (true, rest)
        } else {
            (false, pattern)
        };
        Pattern { anchored, comps: rest.split('/').map(str::to_lowercase).collect() }
    }

    /// `path` holds the lowercased components below the volume root.
    fn matches(&self, path: &[String]) -> bool {
        let k = self.comps.len();
        if path.len() < k || (self.anchored && path.len() != k) {
            return false;
        }
        self.matches_at(path, path.len())
    }

    /// Whether `path` lies inside a location this pattern names: an anchored
    /// pattern must match the start of `path`, a floating one any run of it.
    fn contains(&self, path: &[String]) -> bool {
        let k = self.comps.len();
        if path.len() < k {
            return false;
        }
        if self.anchored { self.matches_at(path, k) } else { (k..=path.len()).any(|end| self.matches_at(path, end)) }
    }

    /// Do the components ending just before `end` match?
    fn matches_at(&self, path: &[String], end: usize) -> bool {
        let window = &path[end - self.comps.len()..end];
        // Check the last component first: it fails fastest.
        self.comps.iter().zip(window).rev().all(|(p, c)| wildcard(p, c))
    }
}

/// A rule's patterns and exclusions, compiled once.
struct Compiled {
    patterns: Vec<Pattern>,
    exclude: Vec<Pattern>,
}

impl Compiled {
    fn new(rule: &Rule) -> Compiled {
        Compiled {
            patterns: rule.patterns.iter().map(|p| Pattern::new(p)).collect(),
            exclude: rule.exclude.iter().map(|p| Pattern::new(p)).collect(),
        }
    }

    fn applies(&self, comps: &[String]) -> bool {
        self.patterns.iter().any(|p| p.matches(comps)) && !self.exclude.iter().any(|p| p.contains(comps))
    }
}

/// Glob match where `*` matches any run of characters.
fn wildcard(pattern: &str, text: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == text;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !text.starts_with(first) || text.len() < first.len() + last.len() || !text.ends_with(last) {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    true
}

fn passes_check(check: Check, path: &Path) -> bool {
    match check {
        Check::None => true,
        Check::Sibling(name) => path.parent().is_some_and(|p| p.join(name).is_file()),
        Check::Inside(name) => path.join(name).is_file(),
    }
}

/// Lowercased components of `path` below its root or drive prefix.
fn components(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

/// Find known space hogs. Matches smaller than `min_hit` bytes are ignored,
/// and a match hides everything below it, so nothing is counted twice.
pub fn find(result: &ScanResult, min_hit: u64) -> Vec<HintGroup> {
    let compiled: Vec<Compiled> = RULES.iter().map(Compiled::new).collect();
    let mut groups: Vec<HintGroup> = RULES.iter().map(|rule| HintGroup { rule, total: 0, hits: Vec::new() }).collect();

    let mut comps = components(&result.root_path);
    let mut path = result.root_path.clone();
    visit(&result.tree, &mut comps, &mut path, true, &compiled, &mut groups, min_hit);

    groups.retain(|g| !g.hits.is_empty());
    for g in &mut groups {
        g.hits.sort_by_key(|(_, size)| Reverse(*size));
    }
    groups.sort_by_key(|g| Reverse(g.total));
    groups
}

fn visit(
    node: &Node,
    comps: &mut Vec<String>,
    path: &mut PathBuf,
    is_root: bool,
    compiled: &[Compiled],
    groups: &mut [HintGroup],
    min_hit: u64,
) {
    if node.size < min_hit {
        return; // nothing below can reach the threshold either
    }
    if !is_root {
        comps.push(node.name.to_lowercase());
        path.push(&*node.name);
    }

    let target = if node.is_dir() { Target::Dir } else { Target::File };
    let hit = RULES
        .iter()
        .zip(compiled)
        .position(|(rule, c)| rule.target == target && c.applies(comps) && passes_check(rule.check, path));

    if let Some(i) = hit {
        groups[i].total += node.size;
        groups[i].hits.push((path.clone(), node.size));
    } else {
        for child in &node.children {
            visit(child, comps, path, false, compiled, groups, min_hit);
        }
    }

    if !is_root {
        comps.pop();
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comps(path: &str) -> Vec<String> {
        path.split('/').filter(|s| !s.is_empty()).map(str::to_lowercase).collect()
    }

    #[test]
    fn wildcard_matching() {
        assert!(wildcard("*.vhdx", "ext4.vhdx"));
        assert!(!wildcard("*.vhdx", "ext4.vhd"));
        assert!(wildcard("onedrive - *", "onedrive - contoso"));
        assert!(!wildcard("onedrive - *", "onedrive"));
        assert!(wildcard("mstea*_*", "msteams_8wekyb3d8bbwe"));
        assert!(wildcard("a*b*c", "abc"));
        assert!(!wildcard("a*b*c", "acb"));
    }

    #[test]
    fn floating_patterns_match_the_end_of_a_path() {
        let p = Pattern::new("**/AppData/Local/Temp");
        assert!(p.matches(&comps("Users/me/AppData/Local/Temp")));
        assert!(!p.matches(&comps("Users/me/AppData/Local/Temp/sub")));
        assert!(!p.matches(&comps("Local/Temp")));
    }

    #[test]
    fn anchored_patterns_match_from_the_volume_root() {
        let p = Pattern::new("/Windows/Temp");
        assert!(p.matches(&comps("Windows/Temp")));
        assert!(!p.matches(&comps("Users/me/Windows/Temp")));
        let p = Pattern::new("/Users/*/Downloads");
        assert!(p.matches(&comps("Users/Kim/Downloads")));
        assert!(!p.matches(&comps("Users/Kim/Projects/Downloads")));
    }

    #[test]
    fn exclusions_cover_everything_inside_a_location() {
        let p = Pattern::new("/Users/*/AppData");
        assert!(p.contains(&comps("Users/me/AppData/Roaming/npm/node_modules")));
        assert!(!p.contains(&comps("Users/me/Projects/AppData/node_modules")));
        let p = Pattern::new("**/.cache");
        assert!(p.contains(&comps("Users/me/.cache/codex/node/node_modules")));
        assert!(!p.contains(&comps("Users/me/code/web/node_modules")));
    }

    #[test]
    fn app_and_system_copies_are_not_cleanup_candidates() {
        let rule = |id: &str| Compiled::new(RULES.iter().find(|r| r.id == id).unwrap());
        let node_modules = rule("node-modules");
        assert!(node_modules.applies(&comps("Users/me/code/web/node_modules")));
        assert!(!node_modules.applies(&comps("Users/me/AppData/Roaming/npm/node_modules")));
        let vdisk = rule("virtual-disks");
        assert!(vdisk.applies(&comps("Users/me/AppData/Local/Docker/wsl/disk/docker_data.vhdx")));
        assert!(!vdisk.applies(&comps("Program Files/WSL/system.vhd")));
        let iso = rule("disk-images");
        assert!(iso.applies(&comps("Users/me/Downloads/ubuntu.iso")));
        assert!(!iso.applies(&comps("Users/me/AppData/Local/Docker/resources/docker-desktop.iso")));
        let venv = rule("python-venv");
        assert!(!venv.applies(&comps("Users/me/AppData/Local/AnkiProgramFiles/.venv")));
    }

    #[test]
    fn profile_wildcards_and_korean_names() {
        let p = Pattern::new("**/AppData/Local/Google/Chrome/User Data/*/Cache");
        assert!(p.matches(&comps("Users/me/AppData/Local/Google/Chrome/User Data/Profile 1/Cache")));
        let p = Pattern::new("/Users/*/Documents/카카오톡 받은 파일");
        assert!(p.matches(&comps("Users/me/Documents/카카오톡 받은 파일")));
    }

    #[test]
    fn every_rule_pattern_is_well_formed() {
        for rule in RULES {
            assert!(!rule.patterns.is_empty(), "{} has no patterns", rule.id);
            for p in rule.patterns {
                assert!(p.starts_with('/') || p.starts_with("**/"), "{}: {p}", rule.id);
                assert!(!p.ends_with('/'), "{}: {p}", rule.id);
                assert!(!p[3..].contains("**"), "{}: only a leading ** is supported: {p}", rule.id);
            }
            assert!(!rule.title[0].is_empty() && !rule.title[1].is_empty(), "{}", rule.id);
            assert!(!rule.advice[0].is_empty() && !rule.advice[1].is_empty(), "{}", rule.id);
        }
        let mut ids: Vec<_> = RULES.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), RULES.len(), "rule ids must be unique");
    }
}
