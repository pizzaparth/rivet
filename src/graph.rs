//! The code graph: what exists, and how it is connected.
//!
//! Nodes live in one `Vec` and are referred to by position. Files come first, then
//! symbols, then packages (directories).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use crate::model::{Call, FileIndex, Index, Kind, Symbol};

pub type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Package,
    Module,
    Symbol(Kind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    Contains,
    Imports,
    Calls,
    Inherits,
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub to: NodeId,
    pub kind: EdgeKind,
    pub line: usize,
    /// True when the target was picked only because its name is unique.
    pub guess: bool,
}

#[derive(Debug)]
pub struct Node {
    pub kind: NodeKind,
    pub name: String,
    pub file: Option<usize>,
    pub symbol: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

pub struct Graph {
    pub files: Vec<(String, FileIndex)>,
    pub nodes: Vec<Node>,
    /// Third-party packages imported by each file.
    pub external: Vec<BTreeSet<String>>,
    out: Vec<Vec<Edge>>,
    into: Vec<Vec<Edge>>,
    first_symbol: Vec<NodeId>,
}

impl Graph {
    pub fn build(index: Index) -> Graph {
        let files: Vec<(String, FileIndex)> = index.files.into_iter().collect();
        let mut nodes: Vec<Node> = files
            .iter()
            .enumerate()
            .map(|(i, (path, _))| Node {
                kind: NodeKind::Module,
                name: path.clone(),
                file: Some(i),
                symbol: None,
            })
            .collect();
        let mut first_symbol = Vec::with_capacity(files.len());
        for (i, (_, file)) in files.iter().enumerate() {
            first_symbol.push(nodes.len());
            nodes.extend(file.symbols.iter().enumerate().map(|(s, symbol)| Node {
                kind: NodeKind::Symbol(symbol.kind),
                name: symbol.qualified.clone(),
                file: Some(i),
                symbol: Some(s),
            }));
        }
        let mut graph = Graph {
            out: vec![Vec::new(); nodes.len()],
            into: vec![Vec::new(); nodes.len()],
            external: Vec::new(),
            files,
            nodes,
            first_symbol,
        };
        graph.add_containment();
        let resolver = Resolver::new(&graph);
        let edges = resolver.edges();
        graph.external = resolver.external;
        for (from, edge) in edges {
            graph.connect(from, edge);
        }
        graph
    }

    fn connect(&mut self, from: NodeId, edge: Edge) {
        let known = self.out[from].iter().any(|e| e.to == edge.to && e.kind == edge.kind);
        if !known {
            self.out[from].push(edge);
            self.into[edge.to].push(Edge { to: from, ..edge });
        }
    }

    fn add_containment(&mut self) {
        let contains = |to| Edge { to, kind: EdgeKind::Contains, line: 0, guess: false };
        let mut packages: HashMap<String, NodeId> = HashMap::new();
        for i in 0..self.files.len() {
            for s in 0..self.files[i].1.symbols.len() {
                let owner = match self.files[i].1.symbols[s].parent {
                    Some(parent) => self.first_symbol[i] + parent,
                    None => i,
                };
                self.connect(owner, contains(self.first_symbol[i] + s));
            }
            // Link the file to its directory, and each directory to the one above.
            let mut child = i;
            let mut path = self.files[i].0.clone();
            while let Some((dir, _)) = path.rsplit_once('/') {
                let dir = dir.to_string();
                let known = packages.get(&dir).copied();
                let package = known.unwrap_or_else(|| {
                    self.nodes.push(Node {
                        kind: NodeKind::Package,
                        name: dir.clone(),
                        file: None,
                        symbol: None,
                    });
                    self.out.push(Vec::new());
                    self.into.push(Vec::new());
                    packages.insert(dir.clone(), self.nodes.len() - 1);
                    self.nodes.len() - 1
                });
                self.connect(package, contains(child));
                if known.is_some() {
                    break;
                }
                child = package;
                path = dir;
            }
        }
    }

    // ---- lookups ----

    pub fn modules(&self) -> std::ops::Range<NodeId> {
        0..self.files.len()
    }

    pub fn symbols(&self) -> impl Iterator<Item = (NodeId, &Symbol)> {
        self.nodes.iter().enumerate().filter_map(|(id, _)| Some((id, self.symbol(id)?)))
    }

    pub fn symbol(&self, id: NodeId) -> Option<&Symbol> {
        let node = &self.nodes[id];
        Some(&self.files[node.file?].1.symbols[node.symbol?])
    }

    pub fn symbol_node(&self, file: usize, symbol: usize) -> NodeId {
        self.first_symbol[file] + symbol
    }

    /// Path of the file a node lives in. Packages give their directory.
    pub fn path(&self, id: NodeId) -> &str {
        match self.nodes[id].file {
            Some(file) => &self.files[file].0,
            None => &self.nodes[id].name,
        }
    }

    /// `path:line` for symbols, and just the path for modules.
    pub fn location(&self, id: NodeId) -> String {
        match self.symbol(id) {
            Some(symbol) => format!("{}:{}", self.path(id), symbol.start),
            None => self.path(id).to_string(),
        }
    }

    pub fn edges(&self, id: NodeId, direction: Direction) -> &[Edge] {
        match direction {
            Direction::Out => &self.out[id],
            Direction::In => &self.into[id],
        }
    }

    pub fn neighbours(&self, id: NodeId, kind: EdgeKind, direction: Direction) -> Vec<NodeId> {
        self.edges(id, direction).iter().filter(|e| e.kind == kind).map(|e| e.to).collect()
    }

    /// Targets of `kind` edges, without the ones matched only by name.
    fn certain_neighbours(&self, id: NodeId, kind: EdgeKind) -> Vec<NodeId> {
        self.out[id].iter().filter(|e| e.kind == kind && !e.guess).map(|e| e.to).collect()
    }

    /// Finds nodes by `name`, `Class.name`, `path`, or `path:name`. Exact matches win.
    pub fn find(&self, text: &str) -> Vec<NodeId> {
        let (path, name) = match text.rsplit_once(':') {
            Some((path, name)) => (Some(path), name),
            None => (None, text),
        };
        let in_path = |id: NodeId| path.is_none_or(|p| is_path_suffix(self.path(id), p));
        let exact: Vec<_> = (0..self.nodes.len())
            .filter(|&id| self.nodes[id].name == name && in_path(id))
            .collect();
        if !exact.is_empty() {
            return exact;
        }
        (0..self.nodes.len())
            .filter(|&id| match self.symbol(id) {
                Some(symbol) => {
                    let tail = format!(".{name}");
                    (symbol.name == name || symbol.qualified.ends_with(&tail)) && in_path(id)
                }
                None => path.is_none() && is_path_suffix(&self.nodes[id].name, name),
            })
            .collect()
    }

    // ---- traversal ----

    /// Everything reachable from `start`, with its distance, nearest first.
    pub fn reachable(
        &self,
        start: NodeId,
        kind: EdgeKind,
        direction: Direction,
    ) -> Vec<(NodeId, usize)> {
        let mut seen = HashSet::from([start]);
        let mut queue = VecDeque::from([(start, 0)]);
        let mut found = Vec::new();
        while let Some((id, depth)) = queue.pop_front() {
            for next in self.neighbours(id, kind, direction) {
                if seen.insert(next) {
                    found.push((next, depth + 1));
                    queue.push_back((next, depth + 1));
                }
            }
        }
        found
    }

    /// Shortest route from `from` to any of `targets`, both ends included.
    pub fn path_between(
        &self,
        from: NodeId,
        targets: &[NodeId],
        kind: EdgeKind,
    ) -> Option<Vec<NodeId>> {
        self.route(
            from,
            |id| self.neighbours(id, kind, Direction::Out),
            |id| targets.contains(&id),
            |_| true,
        )
    }

    fn route(
        &self,
        from: NodeId,
        neighbours: impl Fn(NodeId) -> Vec<NodeId>,
        is_target: impl Fn(NodeId) -> bool,
        allowed: impl Fn(NodeId) -> bool,
    ) -> Option<Vec<NodeId>> {
        let mut previous: HashMap<NodeId, NodeId> = HashMap::new();
        let mut queue = VecDeque::from([from]);
        while let Some(id) = queue.pop_front() {
            for next in neighbours(id) {
                if is_target(next) {
                    let mut route = vec![next, id];
                    let mut at = id;
                    while at != from {
                        at = previous[&at];
                        route.push(at);
                    }
                    route.reverse();
                    return Some(route);
                }
                if allowed(next) && next != from && !previous.contains_key(&next) {
                    previous.insert(next, id);
                    queue.push_back(next);
                }
            }
        }
        None
    }

    /// Groups of nodes that can all reach each other, largest first.
    ///
    /// Guessed calls are left out, since one wrong guess can invent a cycle.
    pub fn cycles(&self, kind: EdgeKind) -> Vec<Vec<NodeId>> {
        let next = |id| self.certain_neighbours(id, kind);
        let mut groups = strong_components(self.nodes.len(), next);
        groups.retain(|g| g.len() > 1 || next(g[0]).contains(&g[0]));
        for group in &mut groups {
            group.sort_unstable();
        }
        groups.sort_by_key(|g| (std::cmp::Reverse(g.len()), g[0]));
        groups
    }

    /// One concrete loop through a group returned by `cycles`, first node repeated at the end.
    pub fn example_loop(&self, group: &[NodeId], kind: EdgeKind) -> Vec<NodeId> {
        self.route(
            group[0],
            |id| self.certain_neighbours(id, kind),
            |id| id == group[0],
            |id| group.contains(&id),
        )
        .unwrap_or_default()
    }
}

fn is_path_suffix(path: &str, suffix: &str) -> bool {
    path == suffix || path.strip_suffix(suffix).is_some_and(|rest| rest.ends_with('/'))
}

/// Tarjan's algorithm, written with an explicit stack so deep graphs cannot overflow.
/// Groups come out in dependency order: a group appears after the ones it points to.
pub fn strong_components(count: usize, next: impl Fn(usize) -> Vec<usize>) -> Vec<Vec<usize>> {
    const NEW: usize = usize::MAX;
    let mut order = vec![NEW; count];
    let mut low = vec![0; count];
    let mut on_stack = vec![false; count];
    let mut stack = Vec::new();
    let mut groups = Vec::new();
    let mut clock = 0;

    for root in 0..count {
        if order[root] != NEW {
            continue;
        }
        let mut work = vec![(root, next(root), 0)];
        order[root] = clock;
        low[root] = clock;
        clock += 1;
        stack.push(root);
        on_stack[root] = true;

        while let Some((node, targets, position)) = work.last_mut() {
            let node = *node;
            if let Some(&target) = targets.get(*position) {
                *position += 1;
                if order[target] == NEW {
                    order[target] = clock;
                    low[target] = clock;
                    clock += 1;
                    stack.push(target);
                    on_stack[target] = true;
                    work.push((target, next(target), 0));
                } else if on_stack[target] {
                    low[node] = low[node].min(order[target]);
                }
                continue;
            }
            work.pop();
            if let Some((parent, _, _)) = work.last() {
                low[*parent] = low[*parent].min(low[node]);
            }
            if low[node] == order[node] {
                let mut group = Vec::new();
                while let Some(member) = stack.pop() {
                    on_stack[member] = false;
                    group.push(member);
                    if member == node {
                        break;
                    }
                }
                groups.push(group);
            }
        }
    }
    groups
}

// ---- name resolution ----

/// Method names so common that a unique match says nothing about the receiver.
const COMMON_METHODS: [&str; 58] = [
    "add", "all", "any", "append", "apply", "bind", "call", "catch", "clear", "close", "concat",
    "copy", "count", "create", "decode", "delete", "encode", "end", "entries", "error", "extend",
    "filter", "find", "format", "get", "has", "includes", "index", "insert", "items", "join",
    "keys", "log", "map", "match", "name", "next", "on", "open", "pop", "push", "read", "remove",
    "replace", "run", "send", "set", "slice", "sort", "split", "start", "stop", "strip", "test",
    "then", "update", "values", "write",
];

const JS_EXTENSIONS: [&str; 8] = ["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts"];

enum Binding {
    Module(usize),
    Name(usize, String),
}

struct Resolver<'g> {
    graph: &'g Graph,
    by_path: HashMap<&'g str, usize>,
    /// Top-level symbols of each file.
    top: Vec<HashMap<&'g str, usize>>,
    bindings: Vec<HashMap<&'g str, Binding>>,
    stars: Vec<Vec<usize>>,
    imports: Vec<Vec<(usize, usize)>>,
    external: Vec<BTreeSet<String>>,
    methods: HashMap<&'g str, Vec<NodeId>>,
}

impl<'g> Resolver<'g> {
    fn new(graph: &'g Graph) -> Self {
        let mut resolver = Resolver {
            graph,
            by_path: graph.files.iter().enumerate().map(|(i, f)| (f.0.as_str(), i)).collect(),
            top: Vec::new(),
            bindings: Vec::new(),
            stars: Vec::new(),
            imports: Vec::new(),
            external: Vec::new(),
            methods: HashMap::new(),
        };
        for (_, file) in &graph.files {
            let mut top: HashMap<&str, usize> = HashMap::new();
            for (s, symbol) in file.symbols.iter().enumerate() {
                if symbol.parent.is_none() && symbol.kind != Kind::Method {
                    top.insert(&symbol.name, s);
                }
            }
            resolver.top.push(top);
        }
        for (id, symbol) in graph.symbols() {
            if symbol.kind == Kind::Method {
                resolver.methods.entry(&symbol.name).or_default().push(id);
            }
        }
        for i in 0..graph.files.len() {
            resolver.bind_imports(i);
        }
        resolver
    }

    fn is_python(&self, file: usize) -> bool {
        self.graph.files[file].1.language == "Python"
    }

    fn bind_imports(&mut self, file: usize) {
        let graph = self.graph;
        let mut bindings: HashMap<&str, Binding> = HashMap::new();
        let mut stars = Vec::new();
        let mut targets = Vec::new();
        let mut external = BTreeSet::new();
        for import in &graph.files[file].1.imports {
            let module = self.locate(file, &import.module);
            let known = targets.len();
            if let Some(target) = module {
                if import.names.is_empty() {
                    targets.push((target, import.line));
                }
                if let Some(name) = &import.namespace {
                    bindings.insert(name, Binding::Module(target));
                }
            }
            for item in &import.names {
                if item.name == "*" {
                    stars.extend(module);
                    targets.extend(module.map(|t| (t, import.line)));
                    continue;
                }
                // `from package import module` names a file, not a symbol.
                let submodule = if self.is_python(file) {
                    let dot = if import.module.ends_with('.') { "" } else { "." };
                    self.locate(file, &format!("{}{dot}{}", import.module, item.name))
                } else {
                    None
                };
                let defined_in_module =
                    module.is_some_and(|m| self.top[m].contains_key(item.name.as_str()));
                if let Some(target) = submodule.filter(|_| !defined_in_module) {
                    targets.push((target, import.line));
                    bindings.insert(&item.alias, Binding::Module(target));
                } else if let Some(target) = module {
                    targets.push((target, import.line));
                    bindings.insert(&item.alias, Binding::Name(target, item.name.clone()));
                }
            }
            let is_local = import.module.starts_with(['.', '/']) || import.module.starts_with("@/");
            if targets.len() == known && !is_local {
                external.insert(package_name(&import.module));
            }
        }
        self.bindings.push(bindings);
        self.stars.push(stars);
        self.imports.push(targets);
        self.external.push(external);
    }

    /// Finds the file an import refers to, or `None` for third-party code.
    fn locate(&self, from: usize, module: &str) -> Option<usize> {
        let path = &self.graph.files[from].0;
        let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        if self.is_python(from) {
            self.locate_python(dir, module)
        } else {
            self.locate_js(dir, module)
        }
    }

    fn locate_python(&self, dir: &str, module: &str) -> Option<usize> {
        let name = module.trim_start_matches('.');
        let dots = module.len() - name.len();
        let relative = name.replace('.', "/");
        let try_in = |base: &str| {
            let full = join(base, &relative)?;
            [format!("{full}.py"), join(&full, "__init__.py")?]
                .iter()
                .find_map(|p| self.by_path.get(p.as_str()).copied())
        };
        if dots > 0 {
            let mut base = dir;
            for _ in 1..dots {
                base = base.rsplit_once('/').map_or("", |(up, _)| up);
            }
            return try_in(base);
        }
        // Absolute imports start from a folder that is not itself a package.
        let mut roots = vec!["", "src"];
        roots.extend(dir.match_indices('/').map(|(i, _)| &dir[..i]));
        roots.push(dir);
        roots
            .into_iter()
            .filter(|root| {
                join(root, "__init__.py").is_some_and(|p| !self.by_path.contains_key(p.as_str()))
            })
            .find_map(try_in)
    }

    fn locate_js(&self, dir: &str, module: &str) -> Option<usize> {
        if let Some(rest) = module.strip_prefix("@/") {
            return self.js_file(&format!("src/{rest}")).or_else(|| self.js_file(rest));
        }
        if !module.starts_with('.') {
            return None;
        }
        self.js_file(&join(dir, module)?)
    }

    fn js_file(&self, base: &str) -> Option<usize> {
        let get = |p: &str| self.by_path.get(p).copied();
        // TypeScript code often imports `./x.js` when the file is `./x.ts`.
        let stem = base.strip_suffix(".js").or_else(|| base.strip_suffix(".jsx")).unwrap_or(base);
        get(base)
            .or_else(|| JS_EXTENSIONS.iter().find_map(|e| get(&format!("{base}.{e}"))))
            .or_else(|| JS_EXTENSIONS.iter().find_map(|e| get(&format!("{stem}.{e}"))))
            .or_else(|| JS_EXTENSIONS.iter().find_map(|e| get(&join(base, &format!("index.{e}"))?)))
    }

    fn edges(&self) -> Vec<(NodeId, Edge)> {
        let mut edges = Vec::new();
        for (i, (_, file)) in self.graph.files.iter().enumerate() {
            for &(to, line) in &self.imports[i] {
                if to != i {
                    edges.push((i, Edge { to, kind: EdgeKind::Imports, line, guess: false }));
                }
            }
            for (s, symbol) in file.symbols.iter().enumerate() {
                for base in &symbol.bases {
                    if let Some(to) = self.name(i, base, 0) {
                        let line = symbol.start;
                        let edge = Edge { to, kind: EdgeKind::Inherits, line, guess: false };
                        edges.push((self.graph.symbol_node(i, s), edge));
                    }
                }
            }
            for call in &file.calls {
                let from = call.caller.map_or(i, |s| self.graph.symbol_node(i, s));
                let Some((to, guess)) = self.call(i, call) else {
                    continue;
                };
                let edge = Edge { to, kind: EdgeKind::Calls, line: call.line, guess };
                edges.push((from, edge));
                // Creating an object also runs its constructor.
                if self.graph.symbol(to).is_some_and(|s| s.kind == Kind::Class) {
                    let constructor = if self.is_python(i) { "__init__" } else { "constructor" };
                    if let Some(to) = self.method(to, constructor, 0) {
                        edges.push((from, Edge { to, ..edge }));
                    }
                }
            }
        }
        edges
    }

    /// Looks a name up in a file, following imports and re-exports.
    fn name(&self, file: usize, name: &str, depth: usize) -> Option<NodeId> {
        if depth > 8 {
            return None;
        }
        if let Some(&s) = self.top[file].get(name) {
            return Some(self.graph.symbol_node(file, s));
        }
        match self.bindings[file].get(name) {
            Some(Binding::Module(target)) => return self.default_export(*target, depth + 1),
            Some(Binding::Name(target, original)) if original == "default" => {
                return self.default_export(*target, depth + 1)
            }
            Some(Binding::Name(target, original)) => {
                return self.name(*target, original, depth + 1)
            }
            None => {}
        }
        self.stars[file].iter().find_map(|&star| self.name(star, name, depth + 1))
    }

    fn default_export(&self, file: usize, depth: usize) -> Option<NodeId> {
        let name = self.graph.files[file].1.default_export.as_ref()?;
        self.name(file, name, depth)
    }

    /// Finds a method on a class or the classes it inherits from.
    fn method(&self, class: NodeId, name: &str, depth: usize) -> Option<NodeId> {
        let file = self.graph.nodes[class].file?;
        let position = self.graph.nodes[class].symbol?;
        let symbols = &self.graph.files[file].1.symbols;
        let own = symbols
            .iter()
            .position(|s| s.parent == Some(position) && s.name == name && s.kind == Kind::Method);
        if let Some(s) = own {
            return Some(self.graph.symbol_node(file, s));
        }
        self.inherited(class, name, depth)
    }

    fn inherited(&self, class: NodeId, name: &str, depth: usize) -> Option<NodeId> {
        if depth > 8 {
            return None;
        }
        let file = self.graph.nodes[class].file?;
        self.graph
            .symbol(class)?
            .bases
            .iter()
            .filter_map(|base| self.name(file, base, 0))
            .filter(|&base| base != class)
            .find_map(|base| self.method(base, name, depth + 1))
    }

    fn enclosing_class(&self, file: usize, mut symbol: usize) -> Option<NodeId> {
        let symbols = &self.graph.files[file].1.symbols;
        while let Some(parent) = symbols[symbol].parent {
            if symbols[parent].kind == Kind::Class {
                return Some(self.graph.symbol_node(file, parent));
            }
            symbol = parent;
        }
        None
    }

    /// The target of a call, and whether it is a guess.
    fn call(&self, file: usize, call: &Call) -> Option<(NodeId, bool)> {
        let Some(receiver) = &call.receiver else {
            return self
                .nested(file, call)
                .or_else(|| self.name(file, &call.name, 0))
                .map(|id| (id, false));
        };
        let receiver = receiver.as_str();
        let class = call.caller.and_then(|s| self.enclosing_class(file, s));
        let certain = match receiver {
            "self" | "cls" | "this" => match class {
                Some(class) => self.method(class, &call.name, 0),
                None => self.loose_method(file, &call.name),
            },
            // Without a known base class, the method lives outside the repository.
            "super" | "super()" => {
                return class.and_then(|c| self.inherited(c, &call.name, 0)).map(|id| (id, false))
            }
            _ => match self.bindings[file].get(receiver) {
                Some(Binding::Module(target)) => self.name(*target, &call.name, 0),
                _ => self
                    .name(file, receiver, 0)
                    .filter(|&id| self.graph.symbol(id).is_some_and(|s| s.kind.is_type()))
                    .and_then(|class| self.method(class, &call.name, 0)),
            },
        };
        if let Some(id) = certain {
            return Some((id, false));
        }
        self.only_method_named(file, &call.name).map(|id| (id, true))
    }

    /// `this.x()` outside a class, as in `app.x = function () {}` elsewhere in the file.
    fn loose_method(&self, file: usize, name: &str) -> Option<NodeId> {
        let symbols = &self.graph.files[file].1.symbols;
        let found = symbols
            .iter()
            .position(|s| s.kind == Kind::Method && s.parent.is_none() && s.name == name)?;
        Some(self.graph.symbol_node(file, found))
    }

    /// A function defined inside the one making the call, or inside its parents.
    fn nested(&self, file: usize, call: &Call) -> Option<NodeId> {
        let symbols = &self.graph.files[file].1.symbols;
        let mut scope = call.caller;
        while let Some(owner) = scope {
            let found = symbols.iter().position(|s| {
                s.parent == Some(owner) && s.name == call.name && s.kind != Kind::Method
            });
            if let Some(s) = found {
                return Some(self.graph.symbol_node(file, s));
            }
            scope = symbols[owner].parent;
        }
        None
    }

    fn only_method_named(&self, file: usize, name: &str) -> Option<NodeId> {
        if COMMON_METHODS.contains(&name) {
            return None;
        }
        let same_language: Vec<NodeId> = self
            .methods
            .get(name)?
            .iter()
            .copied()
            .filter(|&id| {
                self.graph.nodes[id].file.is_some_and(|f| self.is_python(f) == self.is_python(file))
            })
            .collect();
        match same_language[..] {
            [only] => Some(only),
            _ => None,
        }
    }
}

/// Joins and normalises a relative path. Gives `None` when it leaves the repository.
fn join(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// `@scope/name/part` gives `@scope/name`, and `os.path` gives `os`.
fn package_name(module: &str) -> String {
    if module.starts_with('@') {
        return module.split('/').take(2).collect::<Vec<_>>().join("/");
    }
    let name = module.strip_prefix("node:").unwrap_or(module);
    name.split(['.', '/']).next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{parse, Lang};

    fn graph(files: &[(&str, &str)]) -> Graph {
        let mut index = Index::default();
        for (path, source) in files {
            let lang = Lang::from_path(path).unwrap();
            index.files.insert(path.to_string(), parse(source, lang).unwrap());
        }
        Graph::build(index)
    }

    fn one(graph: &Graph, name: &str) -> NodeId {
        let found = graph.find(name);
        assert_eq!(found.len(), 1, "{name} should match once");
        found[0]
    }

    fn calls(graph: &Graph, name: &str) -> Vec<String> {
        graph
            .neighbours(one(graph, name), EdgeKind::Calls, Direction::Out)
            .into_iter()
            .map(|id| graph.nodes[id].name.clone())
            .collect()
    }

    #[test]
    fn finds_components() {
        let edges = [vec![1], vec![2], vec![0, 3], vec![4], vec![]];
        let mut groups = strong_components(5, |i| edges[i].clone());
        groups.iter_mut().for_each(|g| g.sort_unstable());
        groups.sort();
        assert_eq!(groups, [vec![0, 1, 2], vec![3], vec![4]]);
    }

    #[test]
    fn python_calls_follow_imports_and_inheritance() {
        let g = graph(&[
            ("pkg/__init__.py", "from .core import build\n"),
            ("pkg/core.py", "class Base:\n    def ping(self): pass\n\nclass Child(Base):\n    def go(self):\n        self.ping()\n\ndef build():\n    return Child()\n"),
            ("main.py", "import pkg\nfrom pkg import core as c\n\ndef run():\n    pkg.build()\n    c.Child()\n"),
        ]);
        assert_eq!(calls(&g, "Child.go"), ["Base.ping"]);
        assert_eq!(calls(&g, "run"), ["build", "Child"]);
        let main = one(&g, "main.py");
        assert_eq!(g.neighbours(main, EdgeKind::Imports, Direction::Out).len(), 2);
    }

    #[test]
    fn a_package_does_not_shadow_the_standard_library() {
        let g = graph(&[
            ("pkg/__init__.py", ""),
            ("pkg/json.py", "def dumps(): pass\n"),
            ("pkg/app.py", "import json\n\ndef run():\n    json.dumps()\n"),
        ]);
        let app = one(&g, "pkg/app.py");
        assert!(g.neighbours(app, EdgeKind::Imports, Direction::Out).is_empty());
        assert_eq!(g.external[app], BTreeSet::from(["json".to_string()]));
    }

    #[test]
    fn js_calls_follow_defaults_and_reexports() {
        let g = graph(&[
            (
                "src/index.ts",
                "export { default as draw } from './draw';\nexport * from './util';\n",
            ),
            ("src/draw.ts", "export default function paint() {}\n"),
            ("src/util.ts", "export const noop = () => {};\n"),
            (
                "src/app.ts",
                "import { draw, noop } from './index.js';\nfunction main() { draw(); noop(); }\n",
            ),
        ]);
        assert_eq!(calls(&g, "main"), ["paint", "noop"]);
    }

    #[test]
    fn unique_method_names_are_marked_as_guesses() {
        let g = graph(&[(
            "a.py",
            "class Door:\n    def unlock(self): pass\n    def get(self): pass\n\ndef enter(door):\n    door.unlock()\n    door.get()\n",
        )]);
        let edges = g.edges(one(&g, "enter"), Direction::Out);
        assert_eq!(edges.len(), 1);
        assert!(edges[0].guess);
    }

    #[test]
    fn cycles_and_paths() {
        let g = graph(&[
            ("a.py", "import b\n"),
            ("b.py", "import c\n"),
            ("c.py", "import a\nimport d\n"),
            ("d.py", "def loop():\n    loop()\n"),
        ]);
        let cycles = g.cycles(EdgeKind::Imports);
        assert_eq!(cycles, [vec![0, 1, 2]]);
        assert_eq!(g.example_loop(&cycles[0], EdgeKind::Imports), [0, 1, 2, 0]);
        assert_eq!(g.cycles(EdgeKind::Calls).len(), 1);
        assert_eq!(g.path_between(0, &[3], EdgeKind::Imports), Some(vec![0, 1, 2, 3]));
        assert_eq!(g.reachable(3, EdgeKind::Imports, Direction::In).len(), 3);
    }
}
