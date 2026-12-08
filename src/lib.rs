#![forbid(unsafe_code)]
//! SigmaOS-distribution-patch-management — quilt-style patch series.
//!
//! Scans a source tree for .pc/ (quilt) or debian/patches (DEP-3)
//! directories: parses series files, patch headers, tracks applied
//! state via .pc/<patch> files, and plans apply/unapply order.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Patch {
    pub name: String,
    pub path: PathBuf,
    pub applied: bool,
    pub subject: Option<String>,
    pub author: Option<String>,
    pub files_touched: Vec<String>,
    pub format: PatchFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchFormat {
    Quilt, // .pc/
    Dep3,  // debian/patches/
}

/// Find patch directories in a source tree.
pub fn find_patch_dirs(root: &Path) -> Vec<(PathBuf, PatchFormat)> {
    let mut out = Vec::new();
    let pc = root.join(".pc");
    if pc.is_dir() {
        out.push((pc, PatchFormat::Quilt));
    }
    let deb = root.join("debian/patches");
    if deb.is_dir() {
        out.push((deb, PatchFormat::Dep3));
    }
    out
}

/// Parse series file (one patch name per line, #-comments allowed).
pub fn parse_series(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Extract patch metadata from a unified diff header.
pub fn parse_patch_header(text: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let mut subject = None;
    let mut author = None;
    let mut files = Vec::new();
    for line in text.lines().take(60) {
        if let Some(s) = line.strip_prefix("Subject: ") {
            subject = Some(s.trim().to_string());
        } else if let Some(a) = line.strip_prefix("From: ") {
            // "From: Name <email>" → author
            author = Some(a.split('<').next().unwrap_or(a).trim().to_string());
        } else if let Some(f) = line.strip_prefix("--- a/") {
            files.push(f.trim_end_matches("\t").trim().to_string());
        } else if line.starts_with("diff --git") {
            // diff --git a/path b/path
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 {
                files.push(parts[2].trim_start_matches("b/").to_string());
            }
        }
        if line.starts_with("diff --git") || line.starts_with("--- ") {
            // continue scanning
        }
        if subject.is_some() && files.len() > 20 {
            break;
        }
    }
    files.sort();
    files.dedup();
    (subject, author, files)
}

/// Scan a patch dir → ordered patch list.
pub fn scan(root: &Path) -> Vec<Patch> {
    let mut out = Vec::new();
    for (dir, fmt) in find_patch_dirs(root) {
        // series file defines order
        let series_path = match fmt {
            PatchFormat::Quilt => dir.join("series"),
            PatchFormat::Dep3 => dir.join("series"),
        };
        let series = std::fs::read_to_string(&series_path)
            .map(|t| parse_series(&t))
            .unwrap_or_default();
        // candidate patch files: .patch extension or series-listed names
        let mut files: Vec<String> = series.clone();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if (n.ends_with(".patch") || !n.contains('.'))
                    && n != "series"
                    && n != "README"
                    && !files.contains(&n)
                {
                    files.push(n);
                }
            }
        }
        files.sort();
        // dedupe marker files (001-foo) vs patch files (001-foo.patch)
        let patched_stems: std::collections::BTreeSet<String> = files
            .iter()
            .filter(|n| n.ends_with(".patch"))
            .map(|n| n.strip_suffix(".patch").unwrap().to_string())
            .collect();
        files.retain(|n| n.ends_with(".patch") || !patched_stems.contains(n.as_str()));
        // quilt: .pc/<patch> file presence = applied
        for name in files {
            let patch_path = dir.join(&name);
            if patch_path
                .extension()
                .map(|e| e != "patch")
                .unwrap_or(false)
                && !patch_path.exists()
            {
                continue;
            }
            // quilt: applied state = .pc/<stem> file (series name minus .patch);
            // dep3: patches under debian/patches are always applied.
            let stem = name.strip_suffix(".patch").unwrap_or(&name);
            let applied_marker = dir.join(stem);
            let is_dep3 = fmt == PatchFormat::Dep3;
            let text = std::fs::read_to_string(&patch_path).unwrap_or_default();
            let (subject, author, files_touched) = parse_patch_header(&text);
            let applied = if is_dep3 {
                patch_path.exists()
            } else {
                applied_marker.exists()
            };
            out.push(Patch {
                name: name.clone(),
                path: patch_path,
                applied,
                subject,
                author,
                files_touched,
                format: fmt,
            });
        }
    }
    out
}

/// Next patch to apply (first unapplied in series order).
pub fn next_to_apply(patches: &[Patch]) -> Option<&Patch> {
    patches.iter().find(|p| !p.applied)
}

/// Patches applied out of order (applied patch whose predecessor isn't).
pub fn order_violations(patches: &[Patch]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_unapplied = false;
    for p in patches {
        if p.applied {
            if seen_unapplied {
                out.push(format!("{}: applied after unapplied patch", p.name));
            }
        } else {
            seen_unapplied = true;
        }
    }
    out
}

/// Total stats.
pub fn stats(patches: &[Patch]) -> (usize, usize) {
    (patches.iter().filter(|p| p.applied).count(), patches.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn mk_tree() -> PathBuf {
        let d = std::env::temp_dir().join(format!("sigmaos-pm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let pc = d.join(".pc");
        fs::create_dir_all(&pc).unwrap();
        fs::write(
            pc.join("series"),
            "001-foo.patch\n002-bar.patch\n003-baz.patch\n",
        )
        .unwrap();
        fs::write(pc.join("001-foo.patch"), "Subject: Add foo\nFrom: Alice <a@x>\n\ndiff --git a/src/foo.c b/src/foo.c\n--- a/src/foo.c\n+++ b/src/foo.c\n@@ -1 +1 @@\n+x\n").unwrap();
        fs::write(
            pc.join("002-bar.patch"),
            "Subject: Add bar\n\n--- a/lib/bar.h\n+++ b/lib/bar.h\n@@ -0,0 +1 @@\n+y\n",
        )
        .unwrap();
        fs::write(
            pc.join("003-baz.patch"),
            "Subject: Add baz\n\n--- a/baz.txt\n+++ b/baz.txt\n@@ -0,0 +1 @@\n+z\n",
        )
        .unwrap();
        // applied marker: .pc/001-foo (no .patch ext) — actually quilt uses .pc/<name> files w/o ext? In real quilt, .pc/patchname exists
        fs::write(pc.join("001-foo"), "").unwrap();
        d
    }

    #[test]
    fn parse_series_file() {
        let s = parse_series("# comment\n001-a.patch\n\n002-b.patch\n");
        assert_eq!(s, vec!["001-a.patch", "002-b.patch"]);
    }

    #[test]
    fn scan_quilt_tree() {
        let d = mk_tree();
        let patches = scan(&d);
        assert_eq!(patches.len(), 3);
        assert_eq!(patches[0].name, "001-foo.patch");
        assert!(patches[0].applied);
        assert!(!patches[1].applied);
        assert_eq!(patches[0].subject.as_deref(), Some("Add foo"));
        assert_eq!(patches[0].author.as_deref(), Some("Alice"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn next_and_violations() {
        let d = mk_tree();
        let patches = scan(&d);
        assert_eq!(next_to_apply(&patches).unwrap().name, "002-bar.patch");
        // apply 003 but not 002 → violation
        fs::write(d.join(".pc/003-baz"), "").unwrap();
        let patches2 = scan(&d);
        let v = order_violations(&patches2);
        assert!(v.iter().any(|x| x.contains("003-baz")));
        let _ = fs::remove_dir_all(&d);
    }
}
