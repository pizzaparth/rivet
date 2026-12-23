//! Turns one source file into symbols, calls and imports.

use anyhow::{Context, Result};
use tree_sitter::{Node, Parser};

use crate::model::{split_words, Call, FileIndex, Fnv, Import, Imported, Kind, Symbol};
use crate::scan;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Python,
    JavaScript,
    TypeScript,
    Tsx,
}

impl Lang {
    pub fn from_path(path: &str) -> Option<Lang> {
        if path.ends_with(".min.js") || path.ends_with(".d.ts") {
            return None;
        }
        match path.rsplit_once('.')?.1 {
            "py" => Some(Lang::Python),
            "js" | "jsx" | "mjs" | "cjs" => Some(Lang::JavaScript),
            "ts" | "mts" | "cts" => Some(Lang::TypeScript),
            "tsx" => Some(Lang::Tsx),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Python => "Python",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript | Lang::Tsx => "TypeScript",
        }
    }

    fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::JavaScript => tree_sitter_javascript::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        }
    }
}

pub fn parse(source: &str, lang: Lang) -> Result<FileIndex> {
    let mut parser = Parser::new();
    parser.set_language(&lang.grammar())?;
    let tree = parser.parse(source, None).context("parser gave no tree")?;
    let mut walker = Walker {
        src: source,
        python: lang == Lang::Python,
        shapes: Vec::new(),
        out: FileIndex {
            hash: Fnv::of(source.as_bytes()),
            language: lang.label().to_string(),
            lines: source.lines().count(),
            has_errors: tree.root_node().has_error(),
            ..FileIndex::default()
        },
    };
    walker.visit(tree.root_node(), Scope::default());
    for (symbol, shape) in walker.out.symbols.iter_mut().zip(&walker.shapes) {
        symbol.shape = shape.0;
    }
    walker.out.findings = scan::scan(tree.root_node(), source, lang == Lang::Python);
    Ok(walker.out)
}

#[derive(Clone, Copy, Default)]
struct Scope {
    func: Option<usize>,
    class: Option<usize>,
    exported: bool,
}

struct Walker<'a> {
    src: &'a str,
    python: bool,
    shapes: Vec<Fnv>,
    out: FileIndex,
}

struct Definition<'t> {
    kind: Kind,
    name: Node<'t>,
    /// The node that holds parameters and base classes.
    body: Node<'t>,
}

const JS_FUNCTIONS: [&str; 3] = ["arrow_function", "function_expression", "generator_function"];

impl<'a> Walker<'a> {
    fn text(&self, node: Node) -> &'a str {
        &self.src[node.byte_range()]
    }

    fn visit(&mut self, node: Node, scope: Scope) {
        let mut inner = scope;
        if node.is_named() {
            if let Some(def) = self.definition(node, scope) {
                inner = self.add_symbol(node, &def, scope);
            }
            self.record(node, scope);
            if node.kind() == "export_statement" {
                inner.exported = true;
            } else if matches!(node.kind(), "statement_block" | "class_body") {
                inner.exported = false;
            }
        }
        if node.child_count() == 0 {
            self.leaf(node, inner);
            return;
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit(child, inner);
        }
    }

    // ---- definitions ----

    fn definition<'t>(&self, node: Node<'t>, scope: Scope) -> Option<Definition<'t>> {
        let named =
            |kind| Some(Definition { kind, name: node.child_by_field_name("name")?, body: node });
        if self.python {
            return match node.kind() {
                "function_definition" if scope.class.is_some() && scope.func.is_none() => {
                    named(Kind::Method)
                }
                "function_definition" => named(Kind::Function),
                "class_definition" => named(Kind::Class),
                "assignment" => {
                    let top = node.parent()?.parent()?.kind() == "module";
                    let left = node.child_by_field_name("left")?;
                    (top && left.kind() == "identifier").then_some(Definition {
                        kind: Kind::Variable,
                        name: left,
                        body: node,
                    })
                }
                _ => None,
            };
        }
        match node.kind() {
            "function_declaration" | "generator_function_declaration" => named(Kind::Function),
            "method_definition" => named(Kind::Method),
            "class_declaration" | "abstract_class_declaration" | "class" => named(Kind::Class),
            "interface_declaration" => named(Kind::Interface),
            "variable_declarator" => {
                let name = node.child_by_field_name("name")?;
                if name.kind() != "identifier" {
                    return None;
                }
                let value = node.child_by_field_name("value");
                if let Some(value) = value {
                    if JS_FUNCTIONS.contains(&value.kind()) {
                        return Some(Definition { kind: Kind::Function, name, body: value });
                    }
                    if value.kind() == "class" && value.child_by_field_name("name").is_none() {
                        return Some(Definition { kind: Kind::Class, name, body: value });
                    }
                    if self.required_module(value).is_some() {
                        return None;
                    }
                }
                let holder = node.parent()?.parent()?.kind();
                matches!(holder, "program" | "export_statement").then_some(Definition {
                    kind: Kind::Variable,
                    name,
                    body: node,
                })
            }
            "field_definition" | "public_field_definition" => {
                let value = node.child_by_field_name("value")?;
                let name = node
                    .child_by_field_name("property")
                    .or_else(|| node.child_by_field_name("name"))?;
                JS_FUNCTIONS.contains(&value.kind()).then_some(Definition {
                    kind: Kind::Method,
                    name,
                    body: value,
                })
            }
            "assignment_expression" => {
                let left = node.child_by_field_name("left")?;
                let right = node.child_by_field_name("right")?;
                let name = left.child_by_field_name("property")?;
                // `app.use = function () {}` adds a method to an object.
                (JS_FUNCTIONS.contains(&right.kind()) && self.text(left) != "module.exports")
                    .then_some(Definition { kind: Kind::Method, name, body: right })
            }
            _ => None,
        }
    }

    fn add_symbol(&mut self, node: Node, def: &Definition, scope: Scope) -> Scope {
        let id = self.out.symbols.len();
        let name = self.text(def.name).trim_matches(['"', '\'']).to_string();
        let parent = scope.func.or(scope.class);
        let qualified = match parent {
            Some(p) => format!("{}.{}", self.out.symbols[p].qualified, name),
            None => name.clone(),
        };
        let doc_text = self.doc(node, def);
        let mut symbol = Symbol {
            exported: if self.python {
                parent.is_none() && !name.starts_with('_')
            } else {
                scope.exported
            },
            name,
            qualified,
            kind: def.kind,
            start: node.start_position().row + 1,
            end: node.end_position().row + 1,
            parent,
            complexity: u32::from(def.kind.is_callable()),
            params: self.param_count(def.body),
            decorated: node.parent().is_some_and(|p| p.kind() == "decorated_definition")
                || has_child(node, "decorator"),
            bases: if def.kind.is_type() { self.bases(def.body) } else { Vec::new() },
            doc: first_line(&doc_text),
            shape: 0,
            tokens: 0,
            words: Default::default(),
        };
        if !self.python {
            // Python docstrings sit inside the body, so the walk counts them already.
            for word in split_words(&doc_text) {
                *symbol.words.entry(word).or_default() += 1;
            }
        }
        self.out.symbols.push(symbol);
        self.shapes.push(Fnv::default());
        match def.kind {
            Kind::Function | Kind::Method => {
                Scope { func: Some(id), class: scope.class, exported: false }
            }
            Kind::Class | Kind::Interface => Scope { func: None, class: Some(id), exported: false },
            Kind::Variable => scope,
        }
    }

    fn param_count(&self, body: Node) -> u32 {
        if body.child_by_field_name("parameter").is_some() {
            return 1; // `x => ...`
        }
        let Some(params) = body.child_by_field_name("parameters") else {
            return 0;
        };
        let mut cursor = params.walk();
        let count = params
            .named_children(&mut cursor)
            .filter(|p| p.kind() != "comment" && !matches!(self.text(*p), "self" | "cls"))
            .count();
        count as u32
    }

    fn bases(&self, body: Node) -> Vec<String> {
        let mut found = Vec::new();
        let mut cursor = body.walk();
        for child in body.children(&mut cursor) {
            if matches!(child.kind(), "class_heritage" | "extends_type_clause")
                || (self.python && child.kind() == "argument_list")
            {
                self.collect_bases(child, &mut found);
            }
        }
        found
    }

    fn collect_bases(&self, node: Node, found: &mut Vec<String>) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "identifier" | "type_identifier" => found.push(self.text(child).to_string()),
                "attribute" | "member_expression" | "nested_type_identifier" => {
                    let text = self.text(child);
                    found.push(text.rsplit('.').next().unwrap_or(text).to_string());
                }
                "extends_clause" | "implements_clause" => self.collect_bases(child, found),
                "generic_type" => {
                    if let Some(name) = child.child_by_field_name("name") {
                        found.push(self.text(name).to_string());
                    }
                }
                _ => {}
            }
        }
    }

    /// The docstring in Python, or the comment just above in JavaScript.
    fn doc(&self, node: Node, def: &Definition) -> String {
        if self.python {
            return def
                .body
                .child_by_field_name("body")
                .and_then(|b| b.named_child(0))
                .filter(|n| n.kind() == "expression_statement")
                .and_then(|n| n.named_child(0))
                .filter(|n| n.kind() == "string")
                .map(|n| self.text(n).trim_matches(['"', '\'', 'r']).to_string())
                .unwrap_or_default();
        }
        let mut outer = node;
        while let Some(parent) = outer.parent() {
            if !matches!(
                parent.kind(),
                "export_statement"
                    | "lexical_declaration"
                    | "variable_declaration"
                    | "expression_statement"
            ) {
                break;
            }
            outer = parent;
        }
        outer
            .prev_sibling()
            .filter(|n| {
                n.kind() == "comment" && n.end_position().row + 1 >= outer.start_position().row
            })
            .map(|n| self.text(n).to_string())
            .unwrap_or_default()
    }

    // ---- calls, imports and branches ----

    fn record(&mut self, node: Node, scope: Scope) {
        let kind = node.kind();
        if self.is_branch(node) {
            if let Some(f) = scope.func {
                self.out.symbols[f].complexity += 1;
            }
        }
        match kind {
            "call" if self.python => self.call(node, "function", scope),
            "call_expression" => {
                self.call(node, "function", scope);
                let is_import =
                    node.child_by_field_name("function").is_some_and(|f| f.kind() == "import");
                if is_import {
                    if let Some(module) = self.first_string_argument(node) {
                        self.add_import(node, Import { module, ..Import::default() });
                    }
                }
            }
            "new_expression" => self.call(node, "constructor", scope),
            "jsx_self_closing_element" | "jsx_opening_element" => {
                if let Some(name) = node.child_by_field_name("name") {
                    if self.text(name).starts_with(char::is_uppercase) {
                        self.push_call(name, node, scope);
                    }
                }
            }
            "import_statement" if self.python => self.python_import(node),
            "import_from_statement" => self.python_from_import(node),
            "import_statement" => self.js_import(node),
            "export_statement" => self.js_export(node),
            "variable_declarator" => self.js_require(node),
            "assignment_expression" => {
                let left = node.child_by_field_name("left").map(|n| self.text(n));
                if left == Some("module.exports") {
                    if let Some(right) = node.child_by_field_name("right") {
                        self.out.default_export = self.declared_name(right);
                    }
                }
            }
            _ => {}
        }
    }

    fn is_branch(&self, node: Node) -> bool {
        match node.kind() {
            "if_statement"
            | "elif_clause"
            | "for_statement"
            | "while_statement"
            | "except_clause"
            | "conditional_expression"
            | "boolean_operator"
            | "case_clause"
            | "if_clause"
            | "for_in_statement"
            | "do_statement"
            | "catch_clause"
            | "ternary_expression"
            | "switch_case" => true,
            "binary_expression" => node
                .child_by_field_name("operator")
                .is_some_and(|op| matches!(op.kind(), "&&" | "||" | "??")),
            _ => false,
        }
    }

    fn call(&mut self, node: Node, field: &str, scope: Scope) {
        if let Some(callee) = node.child_by_field_name(field) {
            self.push_call(callee, node, scope);
        }
    }

    fn push_call(&mut self, callee: Node, node: Node, scope: Scope) {
        let (receiver, name) = match callee.kind() {
            "identifier" => (None, self.text(callee).to_string()),
            "super" => (Some("super".to_string()), "constructor".to_string()),
            "attribute" | "member_expression" => {
                let object = callee.child_by_field_name("object");
                let member = callee
                    .child_by_field_name("attribute")
                    .or_else(|| callee.child_by_field_name("property"));
                let (Some(object), Some(member)) = (object, member) else {
                    return;
                };
                let receiver: String = self.text(object).chars().take(80).collect();
                (Some(receiver), self.text(member).to_string())
            }
            _ => return,
        };
        self.out.calls.push(Call {
            caller: scope.func,
            receiver,
            name,
            line: node.start_position().row + 1,
        });
    }

    fn add_import(&mut self, node: Node, mut import: Import) {
        import.line = node.start_position().row + 1;
        self.out.imports.push(import);
    }

    /// Reads `name` or `name as alias`.
    fn imported(&self, node: Node) -> Imported {
        let name = node.child_by_field_name("name").unwrap_or(node);
        let alias = node.child_by_field_name("alias").unwrap_or(name);
        Imported { name: self.text(name).to_string(), alias: self.text(alias).to_string() }
    }

    fn python_import(&mut self, node: Node) {
        let mut cursor = node.walk();
        let items: Vec<_> = node.children_by_field_name("name", &mut cursor).collect();
        for item in items {
            let Imported { name, alias } = self.imported(item);
            self.add_import(
                node,
                Import { module: name, namespace: Some(alias), ..Import::default() },
            );
        }
    }

    fn python_from_import(&mut self, node: Node) {
        let Some(module) = node.child_by_field_name("module_name") else {
            return;
        };
        let mut cursor = node.walk();
        let mut names: Vec<_> =
            node.children_by_field_name("name", &mut cursor).map(|n| self.imported(n)).collect();
        if has_child(node, "wildcard_import") {
            names.push(Imported { name: "*".into(), alias: "*".into() });
        }
        let module = self.text(module).to_string();
        self.add_import(node, Import { module, names, ..Import::default() });
    }

    fn js_import(&mut self, node: Node) {
        let Some(source) = node.child_by_field_name("source") else {
            return;
        };
        let mut import = Import { module: self.string(source), ..Import::default() };
        if let Some(clause) = child_of_kind(node, "import_clause") {
            let mut cursor = clause.walk();
            for part in clause.named_children(&mut cursor) {
                match part.kind() {
                    "identifier" => import.names.push(Imported {
                        name: "default".into(),
                        alias: self.text(part).to_string(),
                    }),
                    "namespace_import" => {
                        import.namespace = part.named_child(0).map(|n| self.text(n).to_string());
                    }
                    "named_imports" => import.names.extend(self.specifiers(part)),
                    _ => {}
                }
            }
        }
        self.add_import(node, import);
    }

    fn specifiers(&self, list: Node) -> Vec<Imported> {
        let mut cursor = list.walk();
        list.named_children(&mut cursor)
            .filter(|n| matches!(n.kind(), "import_specifier" | "export_specifier"))
            .map(|n| self.imported(n))
            .collect()
    }

    fn js_export(&mut self, node: Node) {
        if has_child(node, "default") {
            let target = node
                .child_by_field_name("declaration")
                .or_else(|| node.child_by_field_name("value"));
            self.out.default_export = target.and_then(|n| self.declared_name(n));
        }
        // `export { a } from "./b"` is an import as far as dependencies go.
        let Some(source) = node.child_by_field_name("source") else {
            return;
        };
        let names = match child_of_kind(node, "export_clause") {
            Some(clause) => self.specifiers(clause),
            None => vec![Imported { name: "*".into(), alias: "*".into() }],
        };
        let module = self.string(source);
        self.add_import(node, Import { module, names, ..Import::default() });
    }

    fn js_require(&mut self, node: Node) {
        let (Some(name), Some(value)) =
            (node.child_by_field_name("name"), node.child_by_field_name("value"))
        else {
            return;
        };
        let Some(module) = self.required_module(value) else {
            return;
        };
        let mut import = Import { module, ..Import::default() };
        if name.kind() == "identifier" {
            import.namespace = Some(self.text(name).to_string());
        } else {
            let mut cursor = name.walk();
            for part in name.named_children(&mut cursor) {
                let key = part.child_by_field_name("key").unwrap_or(part);
                let value = part.child_by_field_name("value").unwrap_or(part);
                import.names.push(Imported {
                    name: self.text(key).to_string(),
                    alias: self.text(value).to_string(),
                });
            }
        }
        self.add_import(node, import);
    }

    fn required_module(&self, value: Node) -> Option<String> {
        let callee = value.child_by_field_name("function")?;
        (self.text(callee) == "require").then(|| self.first_string_argument(value))?
    }

    fn first_string_argument(&self, call: Node) -> Option<String> {
        let first = call.child_by_field_name("arguments")?.named_child(0)?;
        (first.kind() == "string").then(|| self.string(first))
    }

    fn declared_name(&self, node: Node) -> Option<String> {
        if node.kind() == "identifier" {
            return Some(self.text(node).to_string());
        }
        node.child_by_field_name("name").map(|n| self.text(n).to_string())
    }

    fn string(&self, node: Node) -> String {
        self.text(node).trim_matches(['"', '\'', '`']).to_string()
    }

    // ---- words, references and body shape ----

    fn leaf(&mut self, node: Node, scope: Scope) {
        let kind = node.kind();
        let is_name = kind.ends_with("identifier") || kind.ends_with("identifier_pattern");
        let is_text = matches!(kind, "comment" | "string_content" | "string_fragment");
        let text = self.text(node);

        if is_name && !is_definition_name(node) {
            self.out.refs.insert(text.to_string());
        }
        let Some(f) = scope.func else {
            return;
        };
        let symbol = &mut self.out.symbols[f];
        if is_name || is_text {
            for word in split_words(text) {
                *symbol.words.entry(word).or_default() += 1;
            }
        }
        if kind == "comment" {
            return;
        }
        symbol.tokens += 1;
        // Local names and literals are blanked, so renamed copies still match.
        // Member names stay, because they say which operations the code performs.
        let is_member = node.parent().is_some_and(|p| {
            p.child_by_field_name("attribute") == Some(node)
                || p.child_by_field_name("property") == Some(node)
        });
        let shape = &mut self.shapes[f];
        if is_name && is_member {
            shape.write(text.as_bytes());
        } else if is_name {
            shape.write(b"$name");
        } else {
            shape.write(kind.as_bytes());
        }
        shape.write(b" ");
    }
}

fn is_definition_name(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let is = |field| parent.child_by_field_name(field) == Some(node);
    match parent.kind() {
        "function_definition"
        | "class_definition"
        | "function_declaration"
        | "generator_function_declaration"
        | "method_definition"
        | "class_declaration"
        | "abstract_class_declaration"
        | "interface_declaration"
        | "variable_declarator"
        | "public_field_definition"
        | "function_expression" => is("name"),
        "field_definition" => is("property"),
        "assignment" => is("left"),
        _ => false,
    }
}

fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    let found = node.children(&mut cursor).find(|c| c.kind() == kind);
    found
}

fn has_child(node: Node, kind: &str) -> bool {
    child_of_kind(node, kind).is_some()
}

fn first_line(doc: &str) -> String {
    doc.lines()
        .map(|l| l.trim().trim_start_matches(['/', '*', ' ']).trim_end_matches(['/', '*', ' ']))
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbol<'a>(file: &'a FileIndex, qualified: &str) -> &'a Symbol {
        file.symbols
            .iter()
            .find(|s| s.qualified == qualified)
            .unwrap_or_else(|| panic!("no symbol {qualified}"))
    }

    fn call_names(file: &FileIndex) -> Vec<&str> {
        file.calls.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn python_symbols_calls_and_imports() {
        let src = r#"
import os.path as p
from .store import load, save as persist

LIMIT = 3

class Session(Base, mixins.Loud):
    """Holds a login."""
    def refresh(self, token, force=False):
        if token and not force:
            return persist(token)
        for x in token:
            self.touch(x)

def _helper():
    return load()
"#;
        let f = parse(src, Lang::Python).unwrap();
        assert!(!f.has_errors);
        let class = symbol(&f, "Session");
        assert_eq!(class.bases, ["Base", "Loud"]);
        assert_eq!(class.doc, "Holds a login.");
        let refresh = symbol(&f, "Session.refresh");
        assert_eq!(refresh.kind, Kind::Method);
        assert_eq!(refresh.complexity, 4); // base, if, and, for
        assert_eq!(refresh.params, 2);
        assert_eq!(symbol(&f, "LIMIT").kind, Kind::Variable);
        assert!(!symbol(&f, "_helper").exported);
        assert_eq!(call_names(&f), ["persist", "touch", "load"]);
        assert_eq!(f.calls[1].receiver.as_deref(), Some("self"));
        assert_eq!(f.imports[0].module, "os.path");
        assert_eq!(f.imports[0].namespace.as_deref(), Some("p"));
        assert_eq!(f.imports[1].module, ".store");
        assert_eq!(f.imports[1].names[1].alias, "persist");
    }

    #[test]
    fn typescript_symbols_calls_and_imports() {
        let src = r#"
import api, { get as fetchIt } from "./api";
import * as util from "./util";
export { thing } from "./thing";
const { a, b: c } = require("./old");

/** Draws the page. */
export const draw = (x: number) => (x > 1 && x < 9 ? fetchIt(x) : util.noop());

export default class View extends Base implements Shape {
  render() { return new Widget(); }
  close = () => { this.render(); };
}
interface Shape { size: number }
"#;
        let f = parse(src, Lang::TypeScript).unwrap();
        assert!(!f.has_errors);
        let draw = symbol(&f, "draw");
        assert_eq!(draw.kind, Kind::Function);
        assert!(draw.exported);
        assert_eq!(draw.complexity, 3); // base, &&, ternary
        assert_eq!(draw.doc, "Draws the page.");
        assert_eq!(symbol(&f, "View").bases, ["Base", "Shape"]);
        assert_eq!(symbol(&f, "View.close").kind, Kind::Method);
        assert_eq!(symbol(&f, "Shape").kind, Kind::Interface);
        assert_eq!(f.default_export.as_deref(), Some("View"));
        assert_eq!(call_names(&f), ["require", "fetchIt", "noop", "Widget", "render"]);
        let modules: Vec<_> = f.imports.iter().map(|i| i.module.as_str()).collect();
        assert_eq!(modules, ["./api", "./util", "./thing", "./old"]);
        assert_eq!(f.imports[3].names[1].alias, "c");
    }

    #[test]
    fn renamed_copies_share_a_shape() {
        let src = "def a(x):\n    return x.load(1) + 2\n\ndef b(y):\n    return y.load(5) + 9\n\ndef c(y):\n    return y.save(5) + 9\n";
        let f = parse(src, Lang::Python).unwrap();
        assert_eq!(f.symbols[0].shape, f.symbols[1].shape);
        assert_ne!(f.symbols[0].shape, f.symbols[2].shape);
    }

    #[test]
    fn broken_code_still_yields_symbols() {
        let f = parse("def ok():\n    pass\n\ndef broken(:\n", Lang::Python).unwrap();
        assert!(f.has_errors);
        assert_eq!(f.symbols[0].name, "ok");
    }
}
