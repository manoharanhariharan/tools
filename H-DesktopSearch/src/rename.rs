//! Planning a bulk rename of the selected results.
//!
//! Renaming happens on the file names only; find/replace text is never applied to a folder part.
//! A plan is computed and checked before anything is renamed, so a typo cannot scatter half the
//! selection: collisions, empty names and names that would leave their folder fail the whole plan.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The checked result of a find/replace rename.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamePlan {
    /// Source and target, in the order the files were given.
    pub pairs: Vec<(PathBuf, PathBuf)>,
    /// Files the rename leaves alone because the name does not contain the text.
    pub unchanged: usize,
}

impl RenamePlan {
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

/// Replaces `find` in every file name. `case` selects case-sensitive matching.
pub fn plan(
    paths: &[PathBuf],
    find: &str,
    replace: &str,
    case_sensitive: bool,
) -> Result<RenamePlan, String> {
    if find.is_empty() {
        return Err("Enter the text to replace.".into());
    }
    let mut pairs = Vec::new();
    let mut unchanged = 0;
    let mut targets: HashMap<String, PathBuf> = HashMap::new();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return Err(format!(
                "The name of {} cannot be shown as text, so it is left alone.",
                path.display()
            ));
        };
        let new_name = replace_in(name, find, replace, case_sensitive);
        if new_name == name {
            unchanged += 1;
            continue;
        }
        check_name(&new_name)?;
        let folder = path.parent().unwrap_or_else(|| Path::new(""));
        let target = folder.join(&new_name);
        // Windows file systems are case-insensitive, so `A.txt` and `a.txt` are the same target.
        let key = target.to_string_lossy().to_lowercase();
        if let Some(other) = targets.insert(key, path.clone()) {
            return Err(format!(
                "Two selected files would both be named “{new_name}” ({} and {}).",
                other.display(),
                path.display()
            ));
        }
        if target.exists() && !same_path(&target, path) {
            return Err(format!(
                "{} already exists, so renaming {} would replace it.",
                target.display(),
                path.display()
            ));
        }
        pairs.push((path.clone(), target));
    }
    Ok(RenamePlan { pairs, unchanged })
}

/// Replaces the text in a name, case-insensitively by default.
fn replace_in(name: &str, find: &str, replace: &str, case_sensitive: bool) -> String {
    if case_sensitive {
        return name.replace(find, replace);
    }
    let source: Vec<char> = name.chars().collect();
    let needle: Vec<char> = find.chars().collect();
    let mut out = String::with_capacity(name.len());
    let mut i = 0;
    while i < source.len() {
        let fits = i + needle.len() <= source.len()
            && source[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()));
        if fits {
            out.push_str(replace);
            i += needle.len();
        } else {
            out.push(source[i]);
            i += 1;
        }
    }
    out
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("A replacement would leave a file without a name.".into());
    }
    if name.contains(['/', '\\']) {
        return Err(format!(
            "The replacement would move the file into another folder (“{name}”). Use only text, not a path."
        ));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(format!("“{name}” contains a control character."));
    }
    Ok(())
}

/// Whether two paths name the same entry apart from case, as a case-only rename does on Windows.
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Runs a checked plan, stopping at the first failure and reporting how far it got.
pub fn apply(plan: &RenamePlan) -> Result<usize, (usize, String)> {
    let mut done = 0;
    for (from, to) in &plan.pairs {
        if let Err(e) = std::fs::rename(from, to) {
            return Err((done, format!("Could not rename {}: {e}", from.display())));
        }
        done += 1;
    }
    Ok(done)
}

/// Names of the files in a plan that would change, for the dialog preview.
pub fn preview(plan: &RenamePlan) -> Vec<(String, String)> {
    plan.pairs
        .iter()
        .map(|(from, to)| {
            (
                from.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                to.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h-desktop-search-rename-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_extension_changes() {
        let plan = plan(&[PathBuf::from(r"C:\a\report.txt")], ".txt", ".md", false).unwrap();
        assert_eq!(plan.pairs[0].1, PathBuf::from(r"C:\a\report.md"));
    }

    #[test]
    fn folders_are_not_touched() {
        let plan = plan(
            &[PathBuf::from(r"C:\docs\report.txt")],
            "docs",
            "papers",
            false,
        )
        .unwrap();
        assert_eq!(plan.unchanged, 1);
        assert!(plan.is_empty());
    }

    #[test]
    fn matching_is_case_insensitive_by_default() {
        let changed = plan(
            &[PathBuf::from(r"C:\a\REPORT.txt")],
            "report",
            "summary",
            false,
        )
        .unwrap();
        assert_eq!(changed.pairs[0].1, PathBuf::from(r"C:\a\summary.txt"));
        let sensitive = plan(
            &[PathBuf::from(r"C:\a\REPORT.txt")],
            "report",
            "summary",
            true,
        )
        .unwrap();
        assert!(sensitive.is_empty());
    }

    #[test]
    fn non_ascii_names_keep_their_case_rules() {
        let plan = plan(
            &[PathBuf::from(r"C:\a\ÄRGER.txt")],
            "ärger",
            "freude",
            false,
        )
        .unwrap();
        assert_eq!(plan.pairs[0].1, PathBuf::from(r"C:\a\freude.txt"));
    }

    #[test]
    fn an_empty_name_is_refused() {
        let error = plan(&[PathBuf::from(r"C:\a\a.txt")], "a.txt", "", false).unwrap_err();
        assert!(error.contains("without a name"));
    }

    #[test]
    fn a_path_in_the_replacement_is_refused() {
        let error = plan(
            &[PathBuf::from(r"C:\a\a.txt")],
            "a.txt",
            r"sub\b.txt",
            false,
        )
        .unwrap_err();
        assert!(error.contains("another folder"));
    }

    #[test]
    fn two_files_cannot_get_the_same_name() {
        let dir = temp_dir("same");
        let one = dir.join("a1.txt");
        let two = dir.join("a11.txt");
        fs::write(&one, "1").unwrap();
        fs::write(&two, "11").unwrap();
        let error = plan(&[one, two], "1", "", false).unwrap_err();
        assert!(error.contains("both"), "{error}");
    }

    #[test]
    fn a_case_only_rename_is_allowed() {
        let dir = temp_dir("case-only");
        let source = dir.join("report.txt");
        fs::write(&source, "x").unwrap();
        let plan = plan(&[source], "report", "Report", true).unwrap();
        assert_eq!(plan.pairs.len(), 1);
    }

    #[test]
    fn an_existing_target_fails_the_plan() {
        let dir = temp_dir("exists");
        let source = dir.join("a.txt");
        let target = dir.join("b.txt");
        fs::write(&source, "a").unwrap();
        fs::write(&target, "b").unwrap();
        let error = plan(&[source], "a.txt", "b.txt", false).unwrap_err();
        assert!(error.contains("already exists"));
    }

    #[test]
    fn a_checked_plan_renames_and_previews() {
        let dir = temp_dir("apply");
        let source = dir.join("draft-report.txt");
        fs::write(&source, "x").unwrap();
        let plan = plan(&[source], "draft-", "", false).unwrap();
        assert_eq!(
            preview(&plan),
            vec![("draft-report.txt".to_string(), "report.txt".to_string())]
        );
        assert_eq!(apply(&plan), Ok(1));
        assert!(dir.join("report.txt").is_file());
    }
}
