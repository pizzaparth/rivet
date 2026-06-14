//! CodeDNA: a small language for asking questions about code.
//!
//! ```text
//! functions where complexity > 10 and calls "db.query" sort by churn desc limit 5
//! ```

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::analyze;
use crate::graph::{Direction, EdgeKind, Graph, NodeId, NodeKind};
use crate::history::{FileHistory, History};
use crate::model::{Call, Kind};

#[derive(Debug, PartialEq)]
pub struct QueryError {
    pub message: String,
    pub query: String,
    /// Character position of the mistake.
    pub position: usize,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}\n  {}\n  {}^", self.message, self.query, " ".repeat(self.position))
    }
}

impl std::error::Error for QueryError {}

// ---- lexer ----

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Number(f64),
    Symbol(&'static str),
    End,
}

/// A message and the position it is about.
type Problem = (String, usize);

fn lex(source: &str) -> Result<Vec<(Token, usize)>, Problem> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        let c = chars[i];
        let token = if c.is_whitespace() {
            i += 1;
            continue;
        } else if c == '"' || c == '\'' {
            i += 1;
            let begin = i;
            while i < chars.len() && chars[i] != c {
                i += 1;
            }
            if i == chars.len() {
                return Err(("this text has no closing quote".into(), start));
            }
            i += 1;
            Token::Text(chars[begin..i - 1].iter().collect())
        } else if c.is_ascii_digit() {
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            Token::Number(text.parse().map_err(|_| (format!("`{text}` is not a number"), start))?)
        } else if c.is_alphabetic() || c == '_' {
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            Token::Word(chars[start..i].iter().collect::<String>().to_lowercase())
        } else {
            let pair: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            let known = ["<=", ">=", "!=", "==", "<", ">", "=", "(", ")"];
            let Some(symbol) = known.into_iter().find(|s| pair.starts_with(s)) else {
                return Err((format!("unexpected character `{c}`"), start));
            };
            i += symbol.len();
            Token::Symbol(if symbol == "==" { "=" } else { symbol })
        };
        tokens.push((token, start));
    }
    tokens.push((Token::End, chars.len()));
    Ok(tokens)
}

// ---- syntax tree ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Entity {
    Functions,
    Methods,
    Classes,
    Interfaces,
    Variables,
    Modules,
}

const ENTITIES: [(&str, Entity); 6] = [
    ("functions", Entity::Functions),
    ("methods", Entity::Methods),
    ("classes", Entity::Classes),
    ("interfaces", Entity::Interfaces),
    ("variables", Entity::Variables),
    ("modules", Entity::Modules),
];

macro_rules! names {
    ($kind:ident { $($variant:ident = $name:literal),* $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum $kind { $($variant),* }
        impl $kind {
            const ALL: &'static [(&'static str, $kind)] = &[$(($name, $kind::$variant)),*];
        }
    };
}

names!(Field {
    Name = "name", Path = "path", Language = "language", Owner = "owner",
    Complexity = "complexity", Lines = "lines", Params = "params", Churn = "churn",
    Callers = "callers", Callees = "callees", FanIn = "fan_in", FanOut = "fan_out",
});

names!(Relation {
    Calls = "calls", CalledBy = "called_by", Reaches = "reaches", Imports = "imports",
    ImportedBy = "imported_by", Inherits = "inherits",
});

names!(Flag {
    InCycle = "in_cycle", Recursive = "recursive", Unused = "unused", Duplicated = "duplicated",
    Exported = "exported", Documented = "documented", Test = "test",
});

impl Field {
    pub fn name(self) -> &'static str {
        Field::ALL.iter().find(|f| f.1 == self).map_or("", |f| f.0)
    }

    fn is_text(self) -> bool {
        matches!(self, Field::Name | Field::Path | Field::Language | Field::Owner)
    }

    fn fits(self, entity: Entity) -> bool {
        match self {
            Field::Params | Field::Callers | Field::Callees => entity != Entity::Modules,
            Field::FanIn | Field::FanOut => entity == Entity::Modules,
            _ => true,
        }
    }
}

impl Relation {
    fn fits(self, entity: Entity) -> bool {
        match self {
            Relation::Calls | Relation::Imports => true,
            Relation::ImportedBy => entity == Entity::Modules,
            Relation::CalledBy | Relation::Reaches | Relation::Inherits => {
                entity != Entity::Modules
            }
        }
    }
}

impl Flag {
    fn fits(self, entity: Entity) -> bool {
        match self {
            Flag::InCycle | Flag::Test => true,
            _ => entity != Entity::Modules,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Number(f64),
    Text(String),
}

#[derive(Debug, PartialEq)]
enum Expr {
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Compare(Field, &'static str, Value),
    Relation(Relation, String),
    Flag(Flag),
}

#[derive(Debug)]
pub struct Query {
    entity: Entity,
    filter: Option<Expr>,
    sort: Option<(Field, bool)>,
    pub limit: Option<usize>,
    /// Fields mentioned in the query, shown as columns.
    pub fields: Vec<Field>,
}

// ---- parser ----

struct Parser {
    tokens: Vec<(Token, usize)>,
    at: usize,
    entity: Entity,
    fields: Vec<Field>,
}

fn list<T>(items: &[(&str, T)]) -> String {
    items.iter().map(|i| i.0).collect::<Vec<_>>().join(", ")
}

fn look_up<T: Copy>(items: &[(&str, T)], word: &str) -> Option<T> {
    items.iter().find(|i| i.0 == word).map(|i| i.1)
}

/// True when text starts with a word such as `functions`, so it is meant as CodeDNA.
pub fn looks_like_query(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default().to_lowercase();
    look_up(&ENTITIES, &first).is_some()
}

pub fn parse(source: &str) -> Result<Query, QueryError> {
    let parse = || -> Result<Query, Problem> {
        let tokens = lex(source)?;
        let mut parser = Parser { tokens, at: 0, entity: Entity::Functions, fields: Vec::new() };
        parser.query()
    };
    parse().map_err(|(message, position)| QueryError {
        message,
        query: source.replace(['\n', '\t'], " "),
        position,
    })
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }

    fn next(&mut self) -> (Token, usize) {
        let token = self.tokens[self.at].clone();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    fn accept(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Token::Word(w) if w == word);
        if found {
            self.next();
        }
        found
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T, Problem> {
        Err((message.into(), self.tokens[self.at].1))
    }

    fn query(&mut self) -> Result<Query, Problem> {
        let entity = match self.peek() {
            Token::Word(word) => look_up(&ENTITIES, word),
            _ => None,
        };
        let Some(entity) = entity else {
            return self.fail(format!("a query starts with one of: {}", list(&ENTITIES)));
        };
        self.next();
        self.entity = entity;
        let filter = if self.accept("where") { Some(self.any()?) } else { None };
        let mut sort = None;
        if self.accept("sort") {
            if !self.accept("by") {
                return self.fail("expected `by` after `sort`");
            }
            let field = self.field()?;
            let descending = self.accept("desc") || (!self.accept("asc") && !field.is_text());
            sort = Some((field, descending));
        }
        let mut limit = None;
        if self.accept("limit") {
            match self.peek() {
                Token::Number(n) if *n >= 1.0 && n.fract() == 0.0 => limit = Some(*n as usize),
                _ => return self.fail("expected a whole number after `limit`"),
            }
            self.next();
        }
        if *self.peek() != Token::End {
            let expected = if filter.is_some() { "`and`, `or`" } else { "`where`" };
            return self.fail(format!("expected {expected}, `sort by`, `limit` or the end"));
        }
        Ok(Query { entity, filter, sort, limit, fields: std::mem::take(&mut self.fields) })
    }

    fn any(&mut self) -> Result<Expr, Problem> {
        let mut left = self.all()?;
        while self.accept("or") {
            left = Expr::Or(Box::new(left), Box::new(self.all()?));
        }
        Ok(left)
    }

    fn all(&mut self) -> Result<Expr, Problem> {
        let mut left = self.single()?;
        while self.accept("and") {
            left = Expr::And(Box::new(left), Box::new(self.single()?));
        }
        Ok(left)
    }

    fn single(&mut self) -> Result<Expr, Problem> {
        if self.accept("not") {
            return Ok(Expr::Not(Box::new(self.single()?)));
        }
        if *self.peek() == Token::Symbol("(") {
            self.next();
            let inner = self.any()?;
            if *self.peek() != Token::Symbol(")") {
                return self.fail("expected `)`");
            }
            self.next();
            return Ok(inner);
        }
        let Token::Word(word) = self.peek().clone() else {
            return self.fail("expected a condition, such as `complexity > 10`");
        };
        if let Some(flag) = look_up(Flag::ALL, &word) {
            self.check_fit(flag.fits(self.entity), &word)?;
            self.next();
            return Ok(Expr::Flag(flag));
        }
        if let Some(relation) = look_up(Relation::ALL, &word) {
            self.check_fit(relation.fits(self.entity), &word)?;
            self.next();
            return match self.next() {
                (Token::Text(name) | Token::Word(name), _) => Ok(Expr::Relation(relation, name)),
                (_, at) => Err((format!("expected a name in quotes after `{word}`"), at)),
            };
        }
        let field = self.field()?;
        self.comparison(field)
    }

    fn comparison(&mut self, field: Field) -> Result<Expr, Problem> {
        let operator = match self.peek() {
            Token::Symbol(s @ ("<" | "<=" | ">" | ">=" | "=" | "!=")) => *s,
            Token::Word(w) if w == "contains" => "contains",
            _ => return self.fail(format!("expected a comparison after `{}`", field.name())),
        };
        let ordered = matches!(operator, "<" | "<=" | ">" | ">=");
        if field.is_text() && ordered {
            return self.fail(format!("`{}` is text, use `=`, `!=` or `contains`", field.name()));
        }
        if !field.is_text() && operator == "contains" {
            return self.fail(format!("`{}` is a number, use `<`, `>` or `=`", field.name()));
        }
        self.next();
        let value = match (self.next(), field.is_text()) {
            ((Token::Number(n), _), false) => Value::Number(n),
            ((Token::Text(t) | Token::Word(t), _), true) => Value::Text(t.to_lowercase()),
            ((_, at), true) => return Err(("expected text in quotes".into(), at)),
            ((_, at), false) => return Err(("expected a number".into(), at)),
        };
        Ok(Expr::Compare(field, operator, value))
    }

    fn field(&mut self) -> Result<Field, Problem> {
        let word = match self.peek() {
            Token::Word(word) => word.clone(),
            _ => return self.fail("expected a field name"),
        };
        let Some(field) = look_up(Field::ALL, &word) else {
            return self.fail(format!(
                "unknown word `{word}`\nfields:    {}\nrelations: {}\nflags:     {}",
                list(Field::ALL),
                list(Relation::ALL),
                list(Flag::ALL)
            ));
        };
        self.check_fit(field.fits(self.entity), &word)?;
        self.next();
        if !matches!(field, Field::Name | Field::Path) && !self.fields.contains(&field) {
            self.fields.push(field);
        }
        Ok(field)
    }

    fn check_fit(&self, fits: bool, word: &str) -> Result<(), Problem> {
        if fits {
            return Ok(());
        }
        let entity = ENTITIES.iter().find(|e| e.1 == self.entity).map_or("", |e| e.0);
        self.fail(format!("`{word}` does not work with {entity}"))
    }
}

// ---- evaluator ----

/// Runs queries. Slow facts are worked out once, and only when a query needs them.
pub struct Engine<'g> {
    graph: &'g Graph,
    history: &'g History,
    cyclic: OnceCell<HashSet<NodeId>>,
    recursive: OnceCell<HashSet<NodeId>>,
    unused: OnceCell<HashSet<NodeId>>,
    duplicated: OnceCell<HashSet<String>>,
    calls: OnceCell<HashMap<NodeId, Vec<&'g Call>>>,
}

impl<'g> Engine<'g> {
    pub fn new(graph: &'g Graph, history: &'g History) -> Self {
        Engine {
            graph,
            history,
            cyclic: OnceCell::new(),
            recursive: OnceCell::new(),
            unused: OnceCell::new(),
            duplicated: OnceCell::new(),
            calls: OnceCell::new(),
        }
    }

    pub fn run(&self, query: &Query) -> Vec<NodeId> {
        let mut found: Vec<NodeId> = (0..self.graph.nodes.len())
            .filter(|&id| match (query.entity, self.graph.nodes[id].kind) {
                (Entity::Modules, NodeKind::Module) => true,
                (Entity::Functions, NodeKind::Symbol(kind)) => kind.is_callable(),
                (Entity::Methods, NodeKind::Symbol(Kind::Method))
                | (Entity::Classes, NodeKind::Symbol(Kind::Class))
                | (Entity::Interfaces, NodeKind::Symbol(Kind::Interface))
                | (Entity::Variables, NodeKind::Symbol(Kind::Variable)) => true,
                _ => false,
            })
            .filter(|&id| query.filter.as_ref().is_none_or(|f| self.matches(id, f)))
            .collect();
        if let Some((field, descending)) = query.sort {
            found.sort_by(|&a, &b| {
                let order = match (self.value(a, field), self.value(b, field)) {
                    (Value::Number(a), Value::Number(b)) => a.total_cmp(&b),
                    (Value::Text(a), Value::Text(b)) => a.cmp(&b),
                    _ => Ordering::Equal,
                };
                if descending {
                    order.reverse()
                } else {
                    order
                }
            });
        }
        found.truncate(query.limit.unwrap_or(usize::MAX));
        found
    }

    fn value(&self, id: NodeId, field: Field) -> Value {
        let graph = self.graph;
        let symbol = graph.symbol(id);
        let file = graph.nodes[id].file.map(|f| &graph.files[f].1);
        let count = |kind, direction| graph.neighbours(id, kind, direction).len() as f64;
        let number = match field {
            Field::Name => return Value::Text(graph.nodes[id].name.clone()),
            Field::Path => return Value::Text(graph.path(id).to_string()),
            Field::Language => {
                return Value::Text(file.map_or(String::new(), |f| f.language.clone()))
            }
            Field::Owner => {
                let history = self.history.files.get(graph.path(id));
                let owner = history.and_then(FileHistory::owner);
                return Value::Text(owner.map_or(String::new(), |o| o.0.to_string()));
            }
            Field::Complexity => match (symbol, file) {
                (Some(s), Some(f)) if s.kind.is_type() => {
                    let own = graph.nodes[id].symbol;
                    let methods = f.symbols.iter().filter(|m| m.parent == own);
                    methods.map(|m| f64::from(m.complexity)).sum()
                }
                (Some(s), _) => f64::from(s.complexity),
                (None, Some(f)) => f.symbols.iter().map(|s| f64::from(s.complexity)).sum(),
                _ => 0.0,
            },
            Field::Lines => match (symbol, file) {
                (Some(s), _) => s.lines() as f64,
                (None, Some(f)) => f.lines as f64,
                _ => 0.0,
            },
            Field::Params => symbol.map_or(0.0, |s| f64::from(s.params)),
            Field::Churn => self.history.churn(graph.path(id)) as f64,
            Field::Callers => count(EdgeKind::Calls, Direction::In),
            Field::Callees => count(EdgeKind::Calls, Direction::Out),
            Field::FanIn => count(EdgeKind::Imports, Direction::In),
            Field::FanOut => count(EdgeKind::Imports, Direction::Out),
        };
        Value::Number(number)
    }

    pub fn json(&self, id: NodeId, field: Field) -> serde_json::Value {
        match self.value(id, field) {
            Value::Number(n) => (n as u64).into(),
            Value::Text(t) => t.into(),
        }
    }

    /// A field as it should be shown to a person.
    pub fn show(&self, id: NodeId, field: Field) -> String {
        match self.value(id, field) {
            Value::Number(n) => n.to_string(),
            Value::Text(t) => t,
        }
    }

    fn matches(&self, id: NodeId, expr: &Expr) -> bool {
        match expr {
            Expr::And(a, b) => self.matches(id, a) && self.matches(id, b),
            Expr::Or(a, b) => self.matches(id, a) || self.matches(id, b),
            Expr::Not(inner) => !self.matches(id, inner),
            Expr::Flag(flag) => self.flag(id, *flag),
            Expr::Relation(relation, name) => self.relation(id, *relation, name),
            Expr::Compare(field, operator, wanted) => match (self.value(id, *field), wanted) {
                (Value::Number(actual), Value::Number(wanted)) => match *operator {
                    "<" => actual < *wanted,
                    "<=" => actual <= *wanted,
                    ">" => actual > *wanted,
                    ">=" => actual >= *wanted,
                    "!=" => actual != *wanted,
                    _ => actual == *wanted,
                },
                (Value::Text(actual), Value::Text(wanted)) => {
                    let actual = actual.to_lowercase();
                    // `name` means the short name, and `Class.name` also works with `=`.
                    let short = match self.graph.symbol(id) {
                        Some(symbol) if *field == Field::Name => symbol.name.to_lowercase(),
                        _ => actual.clone(),
                    };
                    match *operator {
                        "contains" => short.contains(wanted.as_str()),
                        "!=" => actual != *wanted && short != *wanted,
                        _ => actual == *wanted || short == *wanted,
                    }
                }
                _ => false,
            },
        }
    }

    fn flag(&self, id: NodeId, flag: Flag) -> bool {
        let graph = self.graph;
        let symbol = graph.symbol(id);
        match flag {
            // For a function this means its module is part of an import cycle.
            Flag::InCycle => {
                let cyclic = self.cyclic.get_or_init(|| {
                    graph.cycles(EdgeKind::Imports).into_iter().flatten().collect()
                });
                graph.nodes[id].file.is_some_and(|f| cyclic.contains(&f))
            }
            Flag::Recursive => self
                .recursive
                .get_or_init(|| graph.cycles(EdgeKind::Calls).into_iter().flatten().collect())
                .contains(&id),
            Flag::Unused => self
                .unused
                .get_or_init(|| analyze::unused(graph).into_iter().collect())
                .contains(&id),
            Flag::Duplicated => self
                .duplicated
                .get_or_init(|| {
                    let groups = analyze::duplicates(graph);
                    groups.into_iter().flat_map(|d| d.copies).map(|c| c.location).collect()
                })
                .contains(&graph.location(id)),
            Flag::Exported => symbol.is_some_and(|s| s.exported),
            Flag::Documented => symbol.is_some_and(|s| !s.doc.is_empty()),
            Flag::Test => analyze::is_test_path(graph.path(id)),
        }
    }

    fn named(&self, id: NodeId, name: &str) -> bool {
        let full = &self.graph.nodes[id].name;
        let short = self.graph.symbol(id).map(|s| s.name.as_str());
        full == name || short == Some(name) || full.ends_with(&format!("/{name}"))
    }

    fn relation(&self, id: NodeId, relation: Relation, name: &str) -> bool {
        let graph = self.graph;
        let any = |kind, direction| {
            graph.neighbours(id, kind, direction).into_iter().any(|n| self.named(n, name))
        };
        match relation {
            Relation::Calls => self.calls_text(id, name) || any(EdgeKind::Calls, Direction::Out),
            Relation::CalledBy => any(EdgeKind::Calls, Direction::In),
            Relation::Reaches => {
                self.calls_text(id, name)
                    || graph
                        .reachable(id, EdgeKind::Calls, Direction::Out)
                        .into_iter()
                        .any(|(n, _)| self.named(n, name) || self.calls_text(n, name))
            }
            Relation::Imports => {
                let Some(file) = graph.nodes[id].file else {
                    return false;
                };
                graph.external[file].contains(name)
                    || graph
                        .neighbours(file, EdgeKind::Imports, Direction::Out)
                        .into_iter()
                        .any(|n| self.named(n, name))
            }
            Relation::ImportedBy => any(EdgeKind::Imports, Direction::In),
            Relation::Inherits => {
                graph.symbol(id).is_some_and(|s| s.bases.iter().any(|b| b == name))
                    || graph
                        .reachable(id, EdgeKind::Inherits, Direction::Out)
                        .into_iter()
                        .any(|(n, _)| self.named(n, name))
            }
        }
    }

    /// Compares calls as written, so `db.query` works for third-party code too.
    fn calls_text(&self, id: NodeId, name: &str) -> bool {
        let calls = self.calls.get_or_init(|| {
            let mut calls: HashMap<NodeId, Vec<&Call>> = HashMap::new();
            for (i, (_, file)) in self.graph.files.iter().enumerate() {
                for call in &file.calls {
                    // The file gets every call in it, and the function gets its own.
                    calls.entry(i).or_default().push(call);
                    if let Some(caller) = call.caller {
                        calls.entry(self.graph.symbol_node(i, caller)).or_default().push(call);
                    }
                }
            }
            calls
        });
        let (receiver, method) = match name.rsplit_once('.') {
            Some((receiver, method)) => (Some(receiver), method),
            None => (None, name),
        };
        calls.get(&id).is_some_and(|calls| {
            calls.iter().any(|call| {
                call.name == method
                    && receiver.is_none_or(|wanted| {
                        call.receiver.as_deref().is_some_and(|actual| {
                            actual == wanted || actual.ends_with(&format!(".{wanted}"))
                        })
                    })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Index;
    use crate::parse::{parse as parse_file, Lang};

    fn run(query: &str) -> Vec<String> {
        let source = "import requests\n\nclass Store(Base):\n    def load(self, key):\n        if key and self.db.query(key):\n            return key\n        return self.miss(key)\n\n    def miss(self, key):\n        raise KeyError(key)\n\ndef top(a, b):\n    '''Starts here.'''\n    return Store().load(a)\n\ndef lost():\n    lost()\n";
        let mut index = Index::default();
        index.files.insert("app/a.py".into(), parse_file(source, Lang::Python).unwrap());
        index
            .files
            .insert("app/b.py".into(), parse_file("from .a import top\n", Lang::Python).unwrap());
        let graph = Graph::build(index);
        let history = History::default();
        let query = parse(query).unwrap_or_else(|e| panic!("{e}"));
        let ids = Engine::new(&graph, &history).run(&query);
        ids.into_iter().map(|id| graph.nodes[id].name.clone()).collect()
    }

    #[test]
    fn filters_by_number_and_text() {
        assert_eq!(run("functions where complexity > 2"), ["Store.load"]);
        assert_eq!(run("functions where params = 2"), ["top"]);
        assert_eq!(run("functions where name contains 'O' and not name = load"), ["top", "lost"]);
        assert_eq!(run("classes"), ["Store"]);
        assert_eq!(run("modules where fan_in > 0"), ["app/a.py"]);
    }

    #[test]
    fn follows_relations() {
        assert_eq!(run("functions where calls 'db.query'"), ["Store.load"]);
        assert_eq!(run("functions where reaches \"query\""), ["Store.load", "top"]);
        assert_eq!(run("functions where called_by 'load'"), ["Store.miss"]);
        assert_eq!(run("classes where inherits 'Base'"), ["Store"]);
        assert_eq!(run("modules where imports 'requests'"), ["app/a.py"]);
        assert_eq!(run("modules where imports 'a.py'"), ["app/b.py"]);
    }

    #[test]
    fn flags_sorting_and_limit() {
        assert_eq!(run("functions where recursive"), ["lost"]);
        assert_eq!(run("functions where documented"), ["top"]);
        assert_eq!(run("functions sort by complexity limit 1"), ["Store.load"]);
        assert_eq!(run("functions sort by name desc limit 2"), ["top", "lost"]);
    }

    #[test]
    fn and_binds_tighter_than_or() {
        assert_eq!(run("functions where name = top or name = lost and params > 5"), ["top"]);
        assert!(run("functions where (name = top or name = lost) and params > 5").is_empty());
    }

    #[test]
    fn mistakes_point_at_the_right_place() {
        let problem = |query: &str| {
            let error = parse(query).unwrap_err();
            (error.message, error.position)
        };
        assert_eq!(problem("things").1, 0);
        let (message, position) = problem("functions where size > 3");
        assert!(message.starts_with("unknown word `size`"));
        assert_eq!(position, 16);
        assert_eq!(problem("functions where lines > big").1, 24);
        assert_eq!(problem("functions where name > 'a'").1, 21);
        assert_eq!(problem("functions where (lines > 1").1, 26);
        assert_eq!(problem("functions where calls \"x").1, 22);
        assert_eq!(problem("modules where params > 1").1, 14);
        assert_eq!(problem("functions limit 0").1, 16);
    }
}
