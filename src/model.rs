//! What Rivet remembers about a repository.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Bump this when the saved format or the extractor changes, so old indexes are rebuilt.
pub const INDEX_VERSION: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Function,
    Method,
    Class,
    Interface,
    Variable,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Class => "class",
            Kind::Interface => "interface",
            Kind::Variable => "variable",
        }
    }

    pub fn is_callable(self) -> bool {
        matches!(self, Kind::Function | Kind::Method)
    }

    pub fn is_type(self) -> bool {
        matches!(self, Kind::Class | Kind::Interface)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    /// Name with its enclosing scopes, such as `Session.refresh`.
    pub qualified: String,
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    /// Position of the enclosing symbol in the same file.
    pub parent: Option<usize>,
    pub complexity: u32,
    pub params: u32,
    pub exported: bool,
    pub decorated: bool,
    /// Base classes and implemented interfaces, by name.
    pub bases: Vec<String>,
    /// First line of the doc comment.
    pub doc: String,
    /// Fingerprint of the body with local names and literals removed.
    pub shape: u64,
    pub tokens: u32,
    /// Words found in names, comments and strings, used by search.
    pub words: BTreeMap<String, u32>,
}

impl Symbol {
    pub fn lines(&self) -> usize {
        self.end - self.start + 1
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Call {
    /// Position of the calling symbol, or `None` for module-level code.
    pub caller: Option<usize>,
    pub receiver: Option<String>,
    pub name: String,
    pub line: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Imported {
    pub name: String,
    pub alias: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Import {
    pub module: String,
    /// Local name bound to the whole module.
    pub namespace: Option<String>,
    pub names: Vec<Imported>,
    pub line: usize,
}

/// Something the static checks noticed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub kind: String,
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FileIndex {
    pub hash: u64,
    pub language: String,
    pub lines: usize,
    pub has_errors: bool,
    pub symbols: Vec<Symbol>,
    pub calls: Vec<Call>,
    pub imports: Vec<Import>,
    pub default_export: Option<String>,
    /// Every identifier used somewhere other than its own definition.
    pub refs: BTreeSet<String>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    pub files: BTreeMap<String, FileIndex>,
}

/// 64-bit FNV-1a. Small, and stable between runs and Rust versions.
#[derive(Clone, Copy)]
pub struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub fn of(bytes: &[u8]) -> u64 {
        let mut h = Fnv::default();
        h.write(bytes);
        h.0
    }
}

/// Splits text into lowercase words: `parseHTTPHeader_v2` gives `parse`, `http`, `header`.
pub fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphabetic() {
            words.push(std::mem::take(&mut current));
            continue;
        }
        let previous_lower = i > 0 && chars[i - 1].is_lowercase();
        let acronym_ends = i > 0
            && chars[i - 1].is_uppercase()
            && chars.get(i + 1).is_some_and(|n| n.is_lowercase());
        if c.is_uppercase() && (previous_lower || acronym_ends) {
            words.push(std::mem::take(&mut current));
        }
        current.extend(c.to_lowercase());
    }
    words.push(current);
    words.retain(|w| w.chars().count() > 1);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_identifiers_into_words() {
        assert_eq!(split_words("parseHTTPHeader_v2"), ["parse", "http", "header"]);
        assert_eq!(split_words("load_user"), ["load", "user"]);
        assert!(split_words("x1").is_empty());
    }
}
