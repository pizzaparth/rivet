//! Architecture: inferred layers, and the rules a project sets in `rivet.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::analyze::{self, Limits};
use crate::graph::{strong_components, Direction, EdgeKind, Graph};
use crate::history::History;
use crate::query::{self, Engine};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    limits: ConfigLimits,
    #[serde(default)]
    forbid: Vec<Forbid>,
    #[serde(default)]
    rule: Vec<Rule>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigLimits {
    complexity: Option<u32>,
    class_lines: Option<usize>,
    /// Import cycles that are allowed to exist.
    cycles: Option<usize>,
    /// Findings from `rivet scan` that are allowed to exist.
    findings: Option<usize>,
}

/// Code under `from` must not import code under `to`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Forbid {
    from: String,
    to: String,
    #[serde(default)]
    reason: String,
}

/// A CodeDNA query that must find nothing.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    name: String,
    query: String,
}

#[derive(Debug, Serialize)]
pub struct Violation {
    pub rule: String,
    pub location: String,
    pub detail: String,
}

fn is_under(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

pub fn check(root: &Path, graph: &Graph, history: &History) -> Result<Vec<Violation>> {
    let path = root.join("rivet.toml");
    if !path.exists() {
        bail!(
            "{} does not exist. A small one looks like this:\n\n[limits]\ncomplexity = 15\ncycles = 0",
            path.display()
        );
    }
    let text = fs::read_to_string(&path)?;
    let config: Config =
        toml::from_str(&text).with_context(|| format!("cannot read {}", path.display()))?;
    let mut found = Vec::new();

    let limits = Limits {
        complexity: config.limits.complexity.unwrap_or(u32::MAX),
        class_lines: config.limits.class_lines.unwrap_or(usize::MAX),
    };
    let debt = analyze::debt(graph, limits);
    for (rule, items) in [("complexity", debt.complex), ("class_lines", debt.large_classes)] {
        found.extend(items.into_iter().map(|item| Violation {
            rule: format!("limits.{rule}"),
            location: item.location,
            detail: format!("{} is at {}", item.name, item.value),
        }));
    }

    let cycles = graph.cycles(EdgeKind::Imports);
    if config.limits.cycles.is_some_and(|limit| cycles.len() > limit) {
        for group in &cycles {
            let route = graph.example_loop(group, EdgeKind::Imports);
            let names: Vec<&str> = route.iter().map(|&id| graph.path(id)).collect();
            found.push(Violation {
                rule: "limits.cycles".into(),
                location: graph.location(group[0]),
                detail: names.join(" -> "),
            });
        }
    }

    let findings: Vec<Violation> = graph
        .files
        .iter()
        .flat_map(|(path, file)| file.findings.iter().map(move |f| (path, f)))
        .map(|(path, f)| Violation {
            rule: "limits.findings".into(),
            location: format!("{path}:{}", f.line),
            detail: f.message.clone(),
        })
        .collect();
    if config.limits.findings.is_some_and(|limit| findings.len() > limit) {
        found.extend(findings);
    }

    for forbid in &config.forbid {
        for from in graph.modules().filter(|&id| is_under(graph.path(id), &forbid.from)) {
            for edge in graph.edges(from, Direction::Out) {
                if edge.kind == EdgeKind::Imports && is_under(graph.path(edge.to), &forbid.to) {
                    let reason = match forbid.reason.as_str() {
                        "" => String::new(),
                        reason => format!(" ({reason})"),
                    };
                    found.push(Violation {
                        rule: format!("{} must not import {}", forbid.from, forbid.to),
                        location: format!("{}:{}", graph.path(from), edge.line),
                        detail: format!("imports {}{reason}", graph.path(edge.to)),
                    });
                }
            }
        }
    }

    let engine = Engine::new(graph, history);
    for rule in &config.rule {
        let query = query::parse(&rule.query)
            .with_context(|| format!("the rule \"{}\" has a broken query", rule.name))?;
        for id in engine.run(&query) {
            let values: Vec<String> = query
                .fields
                .iter()
                .map(|&f| format!("{} {}", f.name(), engine.show(id, f)))
                .collect();
            found.push(Violation {
                rule: rule.name.clone(),
                location: graph.location(id),
                detail: format!("{} {}", graph.nodes[id].name, values.join(", ")).trim().into(),
            });
        }
    }
    Ok(found)
}

#[derive(Debug, Serialize)]
pub struct Layer {
    pub level: usize,
    /// Each group is one folder or module, or several that import each other.
    pub groups: Vec<Vec<String>>,
}

/// Sorts folders into layers, so each one only depends on the layers below it.
/// Projects with fewer than three folders are sorted by module instead.
pub fn layers(graph: &Graph) -> Vec<Layer> {
    let sources: Vec<usize> =
        graph.modules().filter(|&id| !analyze::is_test_path(graph.path(id))).collect();
    let folder = |id: usize| graph.path(id).rsplit_once('/').map_or(".", |(dir, _)| dir);
    let folders: BTreeSet<&str> = sources.iter().map(|&id| folder(id)).collect();
    let by_folder = folders.len() >= 3;
    let name = |id: usize| if by_folder { folder(id) } else { graph.path(id) };

    let names: Vec<&str> =
        sources.iter().map(|&id| name(id)).collect::<BTreeSet<_>>().into_iter().collect();
    let position: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let mut needs: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); names.len()];
    for &id in &sources {
        for target in graph.neighbours(id, EdgeKind::Imports, Direction::Out) {
            if let Some(&to) = position.get(name(target)) {
                if to != position[name(id)] {
                    needs[position[name(id)]].insert(to);
                }
            }
        }
    }

    // Components come out with dependencies first, so one pass is enough.
    let groups = strong_components(names.len(), |i| needs[i].iter().copied().collect());
    let mut level = vec![0; names.len()];
    let mut layers: BTreeMap<usize, Vec<Vec<String>>> = BTreeMap::new();
    for mut group in groups {
        let below = group
            .iter()
            .flat_map(|&i| &needs[i])
            .filter(|to| !group.contains(to))
            .map(|&to| level[to] + 1)
            .max()
            .unwrap_or(0);
        for &member in &group {
            level[member] = below;
        }
        group.sort_unstable();
        layers
            .entry(below)
            .or_default()
            .push(group.into_iter().map(|i| names[i].to_string()).collect());
    }
    layers
        .into_iter()
        .rev()
        .map(|(level, mut groups)| {
            groups.sort();
            Layer { level, groups }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Index;
    use crate::parse::{parse, Lang};

    #[test]
    fn folders_become_layers() {
        let mut index = Index::default();
        for (path, source) in [
            ("ui/page.ts", "import { load } from '../core/load';\n"),
            ("core/load.ts", "import { q } from '../db/q';\n"),
            ("db/q.ts", "export const q = 1;\n"),
            ("db/more.ts", "import { q } from './q';\n"),
        ] {
            index.files.insert(path.into(), parse(source, Lang::TypeScript).unwrap());
        }
        let layers = layers(&Graph::build(index));
        let names: Vec<_> = layers.iter().map(|l| l.groups[0][0].as_str()).collect();
        assert_eq!(names, ["ui", "core", "db"]);
    }

    #[test]
    fn folder_names_match_whole_parts() {
        assert!(is_under("src/ui/a.ts", "src/ui"));
        assert!(!is_under("src/uikit/a.ts", "src/ui"));
    }
}
