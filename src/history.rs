//! Reads `git log` once and works out churn, ownership and a monthly timeline.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::graph::Graph;

#[derive(Clone, Debug, Default, Serialize)]
pub struct FileHistory {
    pub commits: usize,
    pub added: usize,
    pub deleted: usize,
    /// Commits per author.
    pub authors: BTreeMap<String, usize>,
    pub first: String,
    pub last: String,
}

impl FileHistory {
    /// The author with the most commits, and their share of all commits.
    pub fn owner(&self) -> Option<(&str, f64)> {
        let (name, commits) = self.authors.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
        Some((name, *commits as f64 / self.commits.max(1) as f64))
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Month {
    pub commits: usize,
    pub added: usize,
    pub deleted: usize,
    /// Files that appeared for the first time.
    pub new_files: usize,
    pub authors: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct History {
    pub files: HashMap<String, FileHistory>,
    pub months: BTreeMap<String, Month>,
}

impl History {
    /// Reads the history of `root`. Gives an empty history outside a Git repository.
    pub fn read(root: &Path) -> History {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["-c", "core.quotepath=off", "log", "--no-merges", "--numstat", "-M"])
            .args(["--relative", "--date=format:%Y-%m-%d", "--format=%x01%aN%x1f%ad", "--", "."])
            .output();
        match output {
            Ok(o) if o.status.success() => parse_log(&String::from_utf8_lossy(&o.stdout)),
            _ => History::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn churn(&self, path: &str) -> usize {
        self.files.get(path).map_or(0, |f| f.commits)
    }
}

fn parse_log(log: &str) -> History {
    let mut history = History::default();
    // The log runs from newest to oldest, so a rename tells us what older entries mean.
    let mut current_name: HashMap<String, String> = HashMap::new();
    for commit in log.split('\u{1}').skip(1) {
        let mut lines = commit.lines();
        let Some((author, date)) = lines.next().and_then(|l| l.split_once('\u{1f}')) else {
            continue;
        };
        let month = history.months.entry(date.chars().take(7).collect()).or_default();
        month.commits += 1;
        month.authors.insert(author.to_string());
        for line in lines {
            let mut fields = line.splitn(3, '\t');
            let (Some(added), Some(deleted), Some(path)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            // Binary files show `-` instead of a count.
            let added: usize = added.parse().unwrap_or(0);
            let deleted: usize = deleted.parse().unwrap_or(0);
            let (old, new) = split_rename(path);
            let name = current_name.get(&new).cloned().unwrap_or_else(|| new.clone());
            if old != new {
                current_name.remove(&new);
                current_name.insert(old, name.clone());
            }
            month.added += added;
            month.deleted += deleted;
            let file = history.files.entry(name).or_default();
            file.commits += 1;
            file.added += added;
            file.deleted += deleted;
            *file.authors.entry(author.to_string()).or_default() += 1;
            file.first = date.to_string();
            if file.last.is_empty() {
                file.last = date.to_string();
            }
        }
    }
    for file in history.files.values() {
        let born: String = file.first.chars().take(7).collect();
        if let Some(month) = history.months.get_mut(&born) {
            month.new_files += 1;
        }
    }
    history
}

/// Reads `old => new` and `dir/{old => new}/file`.
fn split_rename(path: &str) -> (String, String) {
    let Some((left, right)) = path.split_once(" => ") else {
        return (path.to_string(), path.to_string());
    };
    let (Some((prefix, old)), Some((new, suffix))) = (left.split_once('{'), right.split_once('}'))
    else {
        return (left.to_string(), right.to_string());
    };
    let build = |middle: &str| format!("{prefix}{middle}{suffix}").replace("//", "/");
    (build(old), build(new))
}

#[derive(Clone, Debug, Serialize)]
pub struct Hotspot {
    pub module: String,
    pub complexity: u32,
    pub commits: usize,
    pub lines: usize,
    pub score: usize,
    pub owner: String,
}

/// Modules ranked by complexity multiplied by churn.
pub fn hotspots(graph: &Graph, history: &History) -> Vec<Hotspot> {
    let mut rows: Vec<Hotspot> = graph
        .files
        .iter()
        .map(|(path, file)| {
            let complexity = file.symbols.iter().map(|s| s.complexity).sum();
            let commits = history.churn(path);
            let owner = history.files.get(path).and_then(FileHistory::owner);
            Hotspot {
                module: path.clone(),
                complexity,
                commits,
                lines: file.lines,
                score: complexity as usize * commits,
                owner: owner.map_or(String::new(), |o| o.0.to_string()),
            }
        })
        .collect();
    rows.sort_by(|a, b| b.score.cmp(&a.score).then(a.module.cmp(&b.module)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_renames() {
        assert_eq!(split_rename("a.py => b.py"), ("a.py".into(), "b.py".into()));
        assert_eq!(
            split_rename("src/{old => new}/x.py"),
            ("src/old/x.py".into(), "src/new/x.py".into())
        );
        assert_eq!(split_rename("src/{ => lib}/x.py"), ("src/x.py".into(), "src/lib/x.py".into()));
    }

    #[test]
    fn history_follows_a_renamed_file() {
        let log = "\u{1}Ana\u{1f}2024-03-02\n\n5\t1\tnew.py\n\
                   \u{1}Ana\u{1f}2024-02-10\n\n0\t0\told.py => new.py\n\
                   \u{1}Bo\u{1f}2024-01-05\n\n10\t0\told.py\n-\t-\tlogo.png\n";
        let history = parse_log(log);
        let file = &history.files["new.py"];
        assert_eq!((file.commits, file.added, file.deleted), (3, 15, 1));
        assert_eq!((file.first.as_str(), file.last.as_str()), ("2024-01-05", "2024-03-02"));
        assert_eq!(file.owner().map(|o| o.0), Some("Ana"));
        assert!(!history.files.contains_key("old.py"));
        assert_eq!(history.months["2024-01"].new_files, 2);
        assert_eq!(history.months.len(), 3);
    }
}
