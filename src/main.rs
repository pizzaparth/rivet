mod analyze;
mod graph;
mod history;
mod index;
mod model;
mod parse;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use serde::Serialize;
use serde_json::json;

use graph::{Direction, EdgeKind, Graph, NodeId, NodeKind};
use history::History;

/// See how your code holds together.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Repository to work on
    #[arg(short = 'C', long, global = true, default_value = ".")]
    repo: PathBuf,
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    /// Show at most this many rows
    #[arg(short = 'n', long, global = true, default_value_t = 20)]
    limit: usize,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read the repository and save its index
    Index {
        /// Repository to index (same as --repo)
        path: Option<PathBuf>,
    },
    /// Count files, lines and symbols
    Stats,
    /// Find import cycles and recursive functions
    Cycles,
    /// Show how modules depend on each other
    Deps {
        /// Module to inspect; leave out to rank every module
        module: Option<String>,
    },
    /// List what calls a function
    Callers { name: String },
    /// List what a function calls
    Calls { name: String },
    /// Show the shortest route between two functions or modules
    Path { from: String, to: String },
    /// Report complex, large, duplicated and unused code
    Debt,
    /// Rank modules by complexity multiplied by churn
    Hotspots,
    /// Show who works on each module
    Owners {
        /// Only show paths that contain this text
        filter: Option<String>,
    },
}

fn main() -> Result<()> {
    // Deeply nested code needs more stack than the default for worker threads.
    rayon::ThreadPoolBuilder::new().stack_size(16 * 1024 * 1024).build_global()?;
    let cli = Cli::parse();
    let mut out = String::new();
    run(&cli, &mut out)?;
    // A closed pipe, as in `rivet stats | head -1`, is not an error.
    let _ = std::io::stdout().write_all(out.as_bytes());
    Ok(())
}

macro_rules! say {
    ($out:expr) => { $out.push('\n') };
    ($out:expr, $($arg:tt)*) => {{
        $out.push_str(&format!($($arg)*));
        $out.push('\n');
    }};
}

fn load(root: &Path) -> Result<Graph> {
    Ok(Graph::build(index::update(root)?.index))
}

fn emit_json(out: &mut String, value: &impl Serialize) -> Result<()> {
    say!(out, "{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn run(cli: &Cli, out: &mut String) -> Result<()> {
    match &cli.command {
        Command::Index { path } => {
            let started = Instant::now();
            let update = index::update(path.as_ref().unwrap_or(&cli.repo))?;
            say!(
                out,
                "Indexed {} files in {:.2?} ({} parsed, {} unchanged, {} removed)",
                update.index.files.len(),
                started.elapsed(),
                update.parsed,
                update.reused,
                update.removed
            );
            Ok(())
        }
        Command::Stats => stats(cli, out),
        Command::Cycles => cycles(cli, out),
        Command::Deps { module: None } => coupling(cli, out),
        Command::Deps { module: Some(module) } => deps(cli, module, out),
        Command::Callers { name } => call_list(cli, name, Direction::In, out),
        Command::Calls { name } => call_list(cli, name, Direction::Out, out),
        Command::Path { from, to } => path(cli, from, to, out),
        Command::Debt => debt(cli, out),
        Command::Hotspots => hotspots(cli, out),
        Command::Owners { filter } => owners(cli, filter.as_deref(), out),
    }
}

fn stats(cli: &Cli, out: &mut String) -> Result<()> {
    let index = index::update(&cli.repo)?.index;
    let mut languages: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut kinds: BTreeMap<model::Kind, usize> = BTreeMap::new();
    for file in index.files.values() {
        let entry = languages.entry(&file.language).or_default();
        entry.0 += 1;
        entry.1 += file.lines;
        for symbol in &file.symbols {
            *kinds.entry(symbol.kind).or_default() += 1;
        }
    }
    let broken = index.files.values().filter(|f| f.has_errors).count();
    if cli.json {
        let languages: BTreeMap<_, _> = languages
            .into_iter()
            .map(|(name, (files, lines))| (name, json!({ "files": files, "lines": lines })))
            .collect();
        let kinds: BTreeMap<_, _> = kinds.into_iter().map(|(k, n)| (k.label(), n)).collect();
        let value = json!({
            "languages": languages, "symbols": kinds, "files_with_syntax_errors": broken
        });
        return emit_json(out, &value);
    }
    say!(out, "{:<12} {:>7} {:>9}", "language", "files", "lines");
    for (language, (files, lines)) in languages {
        say!(out, "{language:<12} {files:>7} {lines:>9}");
    }
    say!(out);
    for (kind, count) in kinds {
        say!(out, "{:<12} {count:>7}", kind.label());
    }
    if broken > 0 {
        say!(out, "\n{broken} files have syntax errors and were read as far as possible");
    }
    Ok(())
}

fn cycles(cli: &Cli, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let names = |ids: &[NodeId]| -> Vec<String> {
        ids.iter().map(|&id| graph.nodes[id].name.clone()).collect()
    };
    let imports = graph.cycles(EdgeKind::Imports);
    let calls = graph.cycles(EdgeKind::Calls);
    if cli.json {
        let list = |groups: &[Vec<NodeId>]| groups.iter().map(|g| names(g)).collect::<Vec<_>>();
        return emit_json(out, &json!({ "imports": list(&imports), "calls": list(&calls) }));
    }
    for (title, kind, groups) in
        [("Import cycles", EdgeKind::Imports, imports), ("Recursion", EdgeKind::Calls, calls)]
    {
        say!(out, "{title}: {}", groups.len());
        for group in groups.iter().take(cli.limit) {
            let example = names(&graph.example_loop(group, kind)).join(" -> ");
            if group.len() > 2 {
                say!(out, "  {} in one group, for example {example}", group.len());
            } else {
                say!(out, "  {example}");
            }
        }
        more(out, groups.len(), cli.limit);
        say!(out);
    }
    Ok(())
}

fn more(out: &mut String, total: usize, limit: usize) {
    if total > limit {
        say!(out, "  ... and {} more (use -n to show them)", total - limit);
    }
}

fn coupling(cli: &Cli, out: &mut String) -> Result<()> {
    let rows = analyze::coupling(&load(&cli.repo)?);
    if cli.json {
        return emit_json(out, &rows);
    }
    say!(out, "{:>6} {:>8} {:>8} {:>12}  module", "in", "out", "reaches", "instability");
    for row in rows.iter().take(cli.limit) {
        say!(
            out,
            "{:>6} {:>8} {:>8} {:>12.2}  {}",
            row.imported_by,
            row.imports,
            row.reaches,
            row.instability,
            row.module
        );
    }
    more(out, rows.len(), cli.limit);
    Ok(())
}

/// Finds exactly one node, or explains why that is not possible.
fn pick(graph: &Graph, name: &str, accept: impl Fn(NodeKind) -> bool) -> Result<NodeId> {
    let mut found = graph.find(name);
    found.retain(|&id| accept(graph.nodes[id].kind));
    match found[..] {
        [] => bail!("nothing named `{name}` was found"),
        [one] => Ok(one),
        _ => {
            let options: Vec<String> = found
                .iter()
                .take(10)
                .map(|&id| format!("  {}:{}", graph.path(id), graph.nodes[id].name))
                .collect();
            bail!("`{name}` matches {} places, pick one:\n{}", found.len(), options.join("\n"))
        }
    }
}

fn deps(cli: &Cli, module: &str, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let id = pick(&graph, module, |k| k == NodeKind::Module)?;
    let needs = graph.reachable(id, EdgeKind::Imports, Direction::Out);
    let needed_by = graph.reachable(id, EdgeKind::Imports, Direction::In);
    let external = graph::external_imports(&graph, id);
    if cli.json {
        let list = |rows: &[(NodeId, usize)]| {
            rows.iter()
                .map(|(id, depth)| json!({ "module": graph.path(*id), "distance": depth }))
                .collect::<Vec<_>>()
        };
        let value = json!({
            "module": graph.path(id), "needs": list(&needs),
            "needed_by": list(&needed_by), "external": external
        });
        return emit_json(out, &value);
    }
    say!(out, "{}", graph.path(id));
    for (title, rows) in [("needs", needs), ("needed by", needed_by)] {
        let direct = rows.iter().filter(|r| r.1 == 1).count();
        say!(out, "\n{title}: {direct} direct, {} in total", rows.len());
        for (id, depth) in rows.iter().take(cli.limit) {
            say!(out, "{}{}", "  ".repeat(*depth), graph.path(*id));
        }
        more(out, rows.len(), cli.limit);
    }
    if !external.is_empty() {
        say!(out, "\nexternal: {}", external.into_iter().collect::<Vec<_>>().join(", "));
    }
    Ok(())
}

fn call_list(cli: &Cli, name: &str, direction: Direction, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let id = pick(&graph, name, |k| matches!(k, NodeKind::Symbol(_)))?;
    let rows: Vec<_> =
        graph.edges(id, direction).iter().filter(|e| e.kind == EdgeKind::Calls).collect();
    let site = |edge: &graph::Edge| {
        let file = if direction == Direction::In { edge.to } else { id };
        format!("{}:{}", graph.path(file), edge.line)
    };
    if cli.json {
        let rows: Vec<_> = rows
            .iter()
            .map(|e| json!({ "name": graph.nodes[e.to].name, "at": site(e), "guess": e.guess }))
            .collect();
        return emit_json(out, &rows);
    }
    let verb = if direction == Direction::In { "is called by" } else { "calls" };
    say!(out, "{} {verb} {}", graph.nodes[id].name, rows.len());
    for edge in rows.iter().take(cli.limit) {
        let note = if edge.guess { "  (matched by name)" } else { "" };
        say!(out, "  {:<40} {}{note}", graph.nodes[edge.to].name, site(edge));
    }
    more(out, rows.len(), cli.limit);
    Ok(())
}

fn path(cli: &Cli, from: &str, to: &str, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let start = pick(&graph, from, |k| k != NodeKind::Package)?;
    let kind = if graph.nodes[start].kind == NodeKind::Module {
        EdgeKind::Imports
    } else {
        EdgeKind::Calls
    };
    let end = pick(&graph, to, |k| {
        (k == NodeKind::Module) == (kind == EdgeKind::Imports) && k != NodeKind::Package
    })?;
    let route = graph.path_between(start, &[end], kind);
    if cli.json {
        let names: Option<Vec<_>> =
            route.map(|r| r.iter().map(|&id| graph.nodes[id].name.clone()).collect());
        return emit_json(out, &names);
    }
    match route {
        None => say!(out, "no route from {from} to {to}"),
        Some(route) => {
            for (depth, id) in route.into_iter().enumerate() {
                let name = &graph.nodes[id].name;
                let at = graph.location(id);
                let suffix = if *name == at { String::new() } else { format!("  {at}") };
                say!(out, "{}{name}{suffix}", "  ".repeat(depth));
            }
        }
    }
    Ok(())
}

fn debt(cli: &Cli, out: &mut String) -> Result<()> {
    let limits = analyze::Limits::default();
    let debt = analyze::debt(&load(&cli.repo)?, limits);
    if cli.json {
        return emit_json(out, &debt);
    }
    let complex = format!("Functions with complexity over {}", limits.complexity);
    let large = format!("Classes over {} lines", limits.class_lines);
    for (title, rows) in
        [(complex, &debt.complex), (large, &debt.large_classes), ("Unused".into(), &debt.unused)]
    {
        say!(out, "{title}: {}", rows.len());
        for row in rows.iter().take(cli.limit) {
            say!(out, "  {:>5}  {:<40} {}", row.value, row.name, row.location);
        }
        more(out, rows.len(), cli.limit);
        say!(out);
    }
    say!(out, "Duplicated functions: {} groups", debt.duplicates.len());
    for group in debt.duplicates.iter().take(cli.limit) {
        say!(out, "  {} lines, {} copies", group.lines, group.copies.len());
        for copy in &group.copies {
            say!(out, "         {:<40} {}", copy.name, copy.location);
        }
    }
    more(out, debt.duplicates.len(), cli.limit);
    say!(out, "\nImport cycles: {}", debt.import_cycles);
    Ok(())
}

fn read_history(root: &Path) -> Result<History> {
    let history = History::read(root);
    if history.is_empty() {
        bail!("no Git history was found in {}", root.display());
    }
    Ok(history)
}

fn hotspots(cli: &Cli, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let rows = history::hotspots(&graph, &read_history(&cli.repo)?);
    if cli.json {
        return emit_json(out, &rows);
    }
    say!(out, "{:>8} {:>11} {:>8}  module", "score", "complexity", "commits");
    for row in rows.iter().take(cli.limit) {
        say!(out, "{:>8} {:>11} {:>8}  {}", row.score, row.complexity, row.commits, row.module);
    }
    more(out, rows.len(), cli.limit);
    Ok(())
}

fn owners(cli: &Cli, filter: Option<&str>, out: &mut String) -> Result<()> {
    let graph = load(&cli.repo)?;
    let history = read_history(&cli.repo)?;
    let rows: Vec<_> = graph
        .files
        .iter()
        .filter(|(path, _)| filter.is_none_or(|f| path.contains(f)))
        .filter_map(|(path, _)| Some((path, history.files.get(path)?)))
        .collect();
    if cli.json {
        return emit_json(out, &rows.into_iter().collect::<BTreeMap<_, _>>());
    }
    say!(out, "{:<24} {:>6} {:>8}  module", "main author", "share", "authors");
    for (path, file) in rows.iter().take(cli.limit) {
        let (owner, share) = file.owner().unwrap_or(("", 0.0));
        let owner: String = owner.chars().take(24).collect();
        say!(out, "{owner:<24} {:>5.0}% {:>8}  {path}", share * 100.0, file.authors.len());
    }
    more(out, rows.len(), cli.limit);
    Ok(())
}
