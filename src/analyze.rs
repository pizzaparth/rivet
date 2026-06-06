//! Coupling, dead code, duplicates and size checks, computed from the graph.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::graph::{Direction, EdgeKind, Graph, NodeId};
use crate::model::{Kind, Symbol};

/// Bodies shorter than this look alike by accident.
const MIN_DUPLICATE_TOKENS: u32 = 50;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub complexity: u32,
    pub class_lines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { complexity: 10, class_lines: 300 }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Coupling {
    pub module: String,
    pub imported_by: usize,
    pub imports: usize,
    /// Everything this module needs, directly or not.
    pub reaches: usize,
    /// 0 means others depend on it, 1 means it only depends on others.
    pub instability: f64,
    /// High when many modules pass through this one.
    pub bottleneck: usize,
}

pub fn coupling(graph: &Graph) -> Vec<Coupling> {
    let mut rows: Vec<Coupling> = graph
        .modules()
        .map(|id| {
            let imported_by = graph.neighbours(id, EdgeKind::Imports, Direction::In).len();
            let imports = graph.neighbours(id, EdgeKind::Imports, Direction::Out).len();
            let total = (imported_by + imports).max(1);
            Coupling {
                module: graph.path(id).to_string(),
                imported_by,
                imports,
                reaches: graph.reachable(id, EdgeKind::Imports, Direction::Out).len(),
                instability: imports as f64 / total as f64,
                bottleneck: imported_by * imports,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        (b.bottleneck, b.imported_by)
            .cmp(&(a.bottleneck, a.imported_by))
            .then(a.module.cmp(&b.module))
    });
    rows
}

#[derive(Clone, Debug, Serialize)]
pub struct Item {
    pub name: String,
    pub location: String,
    /// The measured value: complexity or line count.
    pub value: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Duplicate {
    pub lines: usize,
    pub copies: Vec<Item>,
}

#[derive(Debug, Serialize)]
pub struct Debt {
    pub complex: Vec<Item>,
    pub large_classes: Vec<Item>,
    pub duplicates: Vec<Duplicate>,
    pub unused: Vec<Item>,
    pub import_cycles: usize,
}

fn item(graph: &Graph, id: NodeId, value: usize) -> Item {
    Item { name: graph.nodes[id].name.clone(), location: graph.location(id), value }
}

pub fn debt(graph: &Graph, limits: Limits) -> Debt {
    let mut complex: Vec<Item> = graph
        .symbols()
        .filter(|(_, s)| s.complexity > limits.complexity)
        .map(|(id, s)| item(graph, id, s.complexity as usize))
        .collect();
    let mut large_classes: Vec<Item> = graph
        .symbols()
        .filter(|(_, s)| s.kind == Kind::Class && s.lines() > limits.class_lines)
        .map(|(id, s)| item(graph, id, s.lines()))
        .collect();
    complex.sort_by_key(|i| std::cmp::Reverse(i.value));
    large_classes.sort_by_key(|i| std::cmp::Reverse(i.value));
    Debt {
        complex,
        large_classes,
        duplicates: duplicates(graph),
        unused: unused(graph)
            .into_iter()
            .map(|id| item(graph, id, graph.symbol(id).map_or(0, Symbol::lines)))
            .collect(),
        import_cycles: graph.cycles(EdgeKind::Imports).len(),
    }
}

/// Functions whose bodies are the same apart from local names and literals.
pub fn duplicates(graph: &Graph) -> Vec<Duplicate> {
    let mut groups: BTreeMap<(u64, u32), Vec<Item>> = BTreeMap::new();
    for (id, symbol) in graph.symbols() {
        if symbol.kind.is_callable() && symbol.tokens >= MIN_DUPLICATE_TOKENS {
            groups.entry((symbol.shape, symbol.tokens)).or_default().push(item(
                graph,
                id,
                symbol.lines(),
            ));
        }
    }
    let mut found: Vec<Duplicate> = groups
        .into_values()
        .filter(|copies| copies.len() > 1)
        .map(|copies| Duplicate { lines: copies[0].value, copies })
        .collect();
    found.sort_by_key(|d| std::cmp::Reverse(d.lines * d.copies.len()));
    found
}

pub fn is_test_path(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    path.split('/').any(|p| matches!(p, "test" | "tests" | "__tests__" | "spec"))
        || file.starts_with("test_")
        || file == "conftest.py"
        || [".test.", ".spec.", "_test."].iter().any(|m| file.contains(m))
}

/// Symbols whose name is never used anywhere in the repository.
///
/// This compares names, not resolved calls, so code reached through a callback or an
/// unknown receiver still counts as used.
pub fn unused(graph: &Graph) -> Vec<NodeId> {
    let used: HashSet<&str> =
        graph.files.iter().flat_map(|(_, f)| f.refs.iter().map(String::as_str)).collect();
    graph
        .symbols()
        .filter(|(id, s)| {
            let entry_point = s.name.starts_with("__")
                || matches!(s.name.as_str(), "main" | "constructor")
                || s.decorated
                || is_test_path(graph.path(*id));
            // Default exports are used under whatever name the importer picks.
            let file = graph.nodes[*id].file.map(|f| &graph.files[f].1);
            let is_default =
                file.is_some_and(|f| f.default_export.as_deref() == Some(s.name.as_str()));
            !entry_point
                && !is_default
                && !used.contains(s.name.as_str())
                && !overrides_unknown_base(graph, *id, s)
        })
        .map(|(id, _)| id)
        .collect()
}

/// A method may be called by a base class that lives outside the repository.
fn overrides_unknown_base(graph: &Graph, id: NodeId, symbol: &Symbol) -> bool {
    let (Some(parent), Some(file)) = (symbol.parent, graph.nodes[id].file) else {
        return false;
    };
    if symbol.kind != Kind::Method {
        return false;
    }
    let mut class = vec![graph.symbol_node(file, parent)];
    let mut seen = HashSet::new();
    while let Some(id) = class.pop() {
        if !seen.insert(id) {
            continue;
        }
        let known = graph.neighbours(id, EdgeKind::Inherits, Direction::Out);
        if graph.symbol(id).is_some_and(|s| s.bases.len() > known.len()) {
            return true;
        }
        class.extend(known);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Index;
    use crate::parse::{parse, Lang};

    fn graph(files: &[(&str, &str)]) -> Graph {
        let mut index = Index::default();
        for (path, source) in files {
            let lang = Lang::from_path(path).unwrap();
            index.files.insert(path.to_string(), parse(source, lang).unwrap());
        }
        Graph::build(index)
    }

    #[test]
    fn unused_skips_callbacks_overrides_and_tests() {
        let g = graph(&[
            ("a.py", "from lib import View\n\ndef callback(): pass\n\ndef lost(): pass\n\nclass Page(View):\n    def get(self): pass\n\nregister(callback, Page)\n"),
            ("tests/test_a.py", "def test_it(): pass\n"),
        ]);
        let names: Vec<_> = unused(&g).into_iter().map(|id| g.nodes[id].name.clone()).collect();
        assert_eq!(names, ["lost"]);
    }

    #[test]
    fn coupling_counts_both_directions() {
        let g = graph(&[("a.py", "import b\n"), ("b.py", "import c\n"), ("c.py", "")]);
        let rows = coupling(&g);
        assert_eq!(rows[0].module, "b.py");
        assert_eq!((rows[0].imported_by, rows[0].imports, rows[0].reaches), (1, 1, 1));
    }

    #[test]
    fn duplicates_ignore_local_names() {
        let body = |a: &str| {
            let step = format!("    {a} = client.load({a}, 3)\n    client.store({a} + 1)\n");
            format!("def f_{a}({a}):\n{}", step.repeat(4))
        };
        let source = format!("{}\n{}", body("x"), body("y"));
        let found = duplicates(&graph(&[("a.py", &source)]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].copies.len(), 2);
    }
}
