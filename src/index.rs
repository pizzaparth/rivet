//! Walks a repository and keeps the saved index up to date.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use ignore::WalkBuilder;
use rayon::prelude::*;

use crate::model::{FileIndex, Fnv, Index, INDEX_VERSION};
use crate::parse::{parse, Lang};

const SKIPPED_DIRS: [&str; 7] =
    ["node_modules", "vendor", "dist", "build", "venv", "__pycache__", "site-packages"];
const MAX_FILE_BYTES: u64 = 1_000_000;

pub struct Update {
    pub index: Index,
    pub parsed: usize,
    pub reused: usize,
    pub removed: usize,
}

fn index_path(root: &Path) -> PathBuf {
    root.join(".rivet").join("index.json")
}

/// Loads the saved index, or an empty one when it is missing or from another version.
fn load(root: &Path) -> Index {
    fs::read(index_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
        .filter(|index| index.version == INDEX_VERSION)
        .unwrap_or_default()
}

fn save(root: &Path, index: &Index) -> Result<()> {
    let path = index_path(root);
    let dir = root.join(".rivet");
    fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    // Keeps the index out of Git without touching the project's own .gitignore.
    fs::write(dir.join(".gitignore"), "*\n")?;
    // Write to a side file first, so an interrupted run never leaves half an index.
    let partial = path.with_extension("json.partial");
    fs::write(&partial, serde_json::to_vec(index)?)?;
    fs::rename(&partial, &path)?;
    Ok(())
}

/// Every supported source file under `root`, relative to it.
fn source_files(root: &Path) -> Vec<(String, Lang)> {
    let mut files: Vec<_> = WalkBuilder::new(root)
        .filter_entry(|entry| {
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || !is_dir || !SKIPPED_DIRS.contains(&name.as_ref())
        })
        .build()
        .flatten()
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter(|entry| entry.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES))
        .filter_map(|entry| {
            let relative = entry.path().strip_prefix(root).ok()?;
            let path = relative.to_string_lossy().replace('\\', "/");
            let lang = Lang::from_path(&path)?;
            Some((path, lang))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// Parses new and changed files, reuses the rest, and saves the result.
pub fn update(root: &Path) -> Result<Update> {
    if !root.is_dir() {
        bail!("{} is not a directory", root.display());
    }
    let mut old = load(root);
    let had = old.files.len();
    let work: Vec<(String, Lang, Option<FileIndex>)> = source_files(root)
        .into_iter()
        .map(|(path, lang)| {
            let known = old.files.remove(&path);
            (path, lang, known)
        })
        .collect();
    let removed = old.files.len();

    let results: Vec<(String, FileIndex, bool)> = work
        .into_par_iter()
        .filter_map(|(path, lang, known)| {
            // Files that are not UTF-8 are skipped.
            let source = fs::read_to_string(root.join(&path)).ok()?;
            match known {
                Some(file) if file.hash == Fnv::of(source.as_bytes()) => Some((path, file, false)),
                _ => Some((path, parse(&source, lang).ok()?, true)),
            }
        })
        .collect();

    let parsed = results.iter().filter(|r| r.2).count();
    let reused = results.len() - parsed;
    let index = Index {
        version: INDEX_VERSION,
        files: results.into_iter().map(|(path, file, _)| (path, file)).collect(),
    };
    if parsed > 0 || removed > 0 || had == 0 {
        save(root, &index)?;
    }
    Ok(Update { index, parsed, reused, removed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_files_are_parsed_again() {
        let root = std::env::temp_dir().join(format!("rivet-index-{}", std::process::id()));
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("a.py"), "def a(): pass\n").unwrap();
        fs::write(root.join("b.js"), "function b() {}\n").unwrap();
        fs::write(root.join("node_modules/c.js"), "function c() {}\n").unwrap();

        let first = update(&root).unwrap();
        assert_eq!((first.parsed, first.reused, first.removed), (2, 0, 0));

        fs::write(root.join("a.py"), "def a2(): pass\n").unwrap();
        let second = update(&root).unwrap();
        assert_eq!((second.parsed, second.reused), (1, 1));
        assert_eq!(second.index.files["a.py"].symbols[0].name, "a2");

        fs::remove_file(root.join("b.js")).unwrap();
        let third = update(&root).unwrap();
        assert_eq!((third.parsed, third.reused, third.removed), (0, 1, 1));

        fs::remove_dir_all(&root).unwrap();
    }
}
