//! The local dashboard: a few embedded files and a small JSON API.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::analyze::{self, Limits};
use crate::graph::{Direction, EdgeKind, Graph, NodeId};
use crate::history::{self, FileHistory, History};
use crate::index;
use crate::query::{self, Engine};
use crate::search::Search;

const PAGE: &str = include_str!("../ui/index.html");
const STYLE: &str = include_str!("../ui/style.css");
const SCRIPT: &str = include_str!("../ui/app.js");
const FONT: &[u8] = include_bytes!("../ui/mona-sans.woff2");
const MAX_ROWS: usize = 200;

struct Project {
    root: PathBuf,
    graph: Graph,
    history: History,
}

impl Project {
    fn load(root: &Path) -> Result<Project> {
        Ok(Project {
            root: root.to_path_buf(),
            graph: Graph::build(index::update(root)?.index),
            history: History::read(root),
        })
    }
}

pub fn serve(root: &Path, port: u16, open: bool) -> Result<()> {
    let mut project = Project::load(root)?;
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow!("cannot listen on port {port}: {e} (try --port)"))?;
    let address =
        format!("http://127.0.0.1:{}", server.server_addr().to_ip().map_or(port, |a| a.port()));
    println!("Rivet is at {address} (press Ctrl+C to stop)");
    if open {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(opener).arg(&address).status();
    }
    for request in server.incoming_requests() {
        if let Err(error) = handle(&mut project, request) {
            eprintln!("request failed: {error}");
        }
    }
    Ok(())
}

/// Only answer requests addressed to this computer, so other websites cannot reach the API.
fn is_local(request: &Request) -> bool {
    let host = request.headers().iter().find(|h| h.field.equiv("Host"));
    host.is_some_and(|h| {
        let value = h.value.as_str();
        let name = value.rsplit_once(':').map_or(value, |(name, _)| name);
        matches!(name, "127.0.0.1" | "localhost")
    })
}

fn handle(project: &mut Project, request: Request) -> Result<()> {
    let send = |request: Request, status: u16, kind: &str, body: Vec<u8>| -> Result<()> {
        let header =
            Header::from_bytes("Content-Type", kind).map_err(|()| anyhow!("bad header"))?;
        let response = Response::from_data(body).with_status_code(status).with_header(header);
        Ok(request.respond(response)?)
    };
    if !is_local(&request) || *request.method() != Method::Get {
        return send(request, 403, "text/plain", b"not allowed".to_vec());
    }
    let url = request.url().to_string();
    let (path, parameters) = url.split_once('?').unwrap_or((&url, ""));
    match path {
        "/" => {
            // Opening the page picks up any changes made since the last visit.
            *project = Project::load(&project.root)?;
            return send(request, 200, "text/html; charset=utf-8", PAGE.into());
        }
        "/style.css" => return send(request, 200, "text/css; charset=utf-8", STYLE.into()),
        "/mona-sans.woff2" => return send(request, 200, "font/woff2", FONT.into()),
        "/app.js" => return send(request, 200, "text/javascript; charset=utf-8", SCRIPT.into()),
        _ => {}
    }
    match api(project, path, &decode_parameters(parameters)) {
        Some(value) => send(request, 200, "application/json", value.to_string().into()),
        None => send(
            request,
            404,
            "application/json",
            json!({ "error": "not found" }).to_string().into(),
        ),
    }
}

fn decode_parameters(text: &str) -> BTreeMap<String, String> {
    text.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_string(), decode(value)))
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn api(project: &Project, path: &str, parameters: &BTreeMap<String, String>) -> Option<Value> {
    let graph = &project.graph;
    let id = || {
        let id: NodeId = parameters.get("id")?.parse().ok()?;
        (id < graph.nodes.len()).then_some(id)
    };
    match path {
        "/api/graph" => Some(overview(project)),
        "/api/module" => {
            id().filter(|id| graph.modules().contains(id)).map(|id| module(project, id))
        }
        "/api/symbol" => id().and_then(|id| symbol(project, id)),
        "/api/debt" => serde_json::to_value(analyze::debt(graph, Limits::default())).ok(),
        "/api/ask" => Some(ask(project, parameters.get("q")?)),
        _ => None,
    }
}

fn overview(project: &Project) -> Value {
    let graph = &project.graph;
    let groups = graph.cycles(EdgeKind::Imports);
    let group_of = |id: NodeId| groups.iter().position(|g| g.contains(&id));
    let scores: BTreeMap<String, history::Hotspot> = history::hotspots(graph, &project.history)
        .into_iter()
        .map(|h| (h.module.clone(), h))
        .collect();
    let modules: Vec<Value> = graph
        .modules()
        .map(|id| {
            let path = graph.path(id);
            let hotspot = &scores[path];
            json!({
                "id": id, "path": path, "lines": hotspot.lines, "complexity": hotspot.complexity,
                "commits": hotspot.commits, "score": hotspot.score, "owner": hotspot.owner,
                "born": project.history.files.get(path).map(|f| &f.first),
                "cycle": group_of(id).is_some(), "test": analyze::is_test_path(path),
            })
        })
        .collect();
    let edges: Vec<Value> = graph
        .modules()
        .flat_map(|from| {
            let group = group_of(from);
            graph.neighbours(from, EdgeKind::Imports, Direction::Out).into_iter().map(move |to| {
                let in_cycle = group.is_some() && group == group_of(to);
                json!([from, to, in_cycle])
            })
        })
        .collect();
    let root = fs::canonicalize(&project.root).unwrap_or_else(|_| project.root.clone());
    json!({
        "name": root.file_name().map(|n| n.to_string_lossy()),
        "symbols": graph.symbols().count(),
        "modules": modules, "edges": edges, "months": project.history.months,
    })
}

fn link(graph: &Graph, id: NodeId) -> Value {
    json!({ "id": id, "name": graph.nodes[id].name, "location": graph.location(id) })
}

fn module(project: &Project, id: NodeId) -> Value {
    let graph = &project.graph;
    let links = |direction| -> Vec<Value> {
        let ids = graph.neighbours(id, EdgeKind::Imports, direction);
        ids.into_iter().map(|id| link(graph, id)).collect()
    };
    let inside: Vec<NodeId> =
        graph.symbols().map(|(s, _)| s).filter(|&s| graph.nodes[s].file == Some(id)).collect();
    let symbols: Vec<Value> = inside
        .iter()
        .filter_map(|&s| {
            let symbol = graph.symbol(s)?;
            Some(json!({
                "id": s, "name": symbol.qualified, "kind": symbol.kind.label(),
                "line": symbol.start, "lines": symbol.lines(), "complexity": symbol.complexity,
            }))
        })
        .collect();
    let members: HashSet<NodeId> = inside.iter().copied().collect();
    let calls: Vec<Value> = inside
        .iter()
        .flat_map(|&from| {
            let to = graph.neighbours(from, EdgeKind::Calls, Direction::Out);
            to.into_iter().map(move |to| (from, to))
        })
        .filter(|(_, to)| members.contains(to))
        .map(|(from, to)| json!([from, to, false]))
        .collect();
    let past = project.history.files.get(graph.path(id));
    json!({
        "id": id, "path": graph.path(id), "symbols": symbols, "calls": calls,
        "imports": links(Direction::Out), "imported_by": links(Direction::In),
        "external": graph.external[id], "findings": graph.files[id].1.findings,
        "history": past, "owner": past.and_then(FileHistory::owner),
    })
}

fn symbol(project: &Project, id: NodeId) -> Option<Value> {
    let graph = &project.graph;
    let symbol = graph.symbol(id)?;
    let links = |direction| -> Vec<Value> {
        let ids = graph.neighbours(id, EdgeKind::Calls, direction);
        ids.into_iter().map(|id| link(graph, id)).collect()
    };
    let text = fs::read_to_string(project.root.join(graph.path(id))).unwrap_or_default();
    let source: Vec<&str> =
        text.lines().skip(symbol.start - 1).take(symbol.lines().min(MAX_ROWS)).collect();
    Some(json!({
        "id": id, "name": symbol.qualified, "kind": symbol.kind.label(), "doc": symbol.doc,
        "module": graph.nodes[id].file, "path": graph.path(id), "line": symbol.start,
        "lines": symbol.lines(), "complexity": symbol.complexity,
        "calls": links(Direction::Out), "callers": links(Direction::In),
        "source": source.join("\n"),
    }))
}

/// Runs CodeDNA when the text starts like a query, and searches by behaviour otherwise.
fn ask(project: &Project, text: &str) -> Value {
    let graph = &project.graph;
    let row = |id: NodeId, notes: Vec<String>| {
        let mut row = link(graph, id);
        row["module"] = json!(graph.nodes[id].file);
        row["notes"] = json!(notes);
        row
    };
    if !query::looks_like_query(text) {
        let hits = Search::new(graph).text(text);
        let rows: Vec<Value> = hits
            .iter()
            .take(30)
            .map(|&(id, score)| row(id, vec![format!("{:.0}% match", score * 100.0)]))
            .collect();
        return json!({ "mode": "search", "total": rows.len(), "rows": rows });
    }
    let query = match query::parse(text) {
        Ok(query) => query,
        Err(error) => return json!({ "error": error.to_string() }),
    };
    let engine = Engine::new(graph, &project.history);
    let found = engine.run(&query);
    let rows: Vec<Value> = found
        .iter()
        .take(MAX_ROWS)
        .map(|&id| {
            let notes =
                query.fields.iter().map(|&f| format!("{} {}", f.name(), engine.show(id, f)));
            row(id, notes.collect())
        })
        .collect();
    json!({ "mode": "query", "total": found.len(), "rows": rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_parameters() {
        let parameters = decode_parameters("q=a+%3E%201&id=7");
        assert_eq!(parameters["q"], "a > 1");
        assert_eq!(parameters["id"], "7");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%é"), "%é");
    }
}
