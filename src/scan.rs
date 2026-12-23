//! Light static checks that look at one function at a time: files left open, and
//! outside input that reaches a dangerous call.

use std::collections::HashSet;

use tree_sitter::Node;

use crate::model::Finding;

const FUNCTIONS: [&str; 7] = [
    "function_definition",
    "function_declaration",
    "generator_function_declaration",
    "generator_function",
    "function_expression",
    "arrow_function",
    "method_definition",
];

const PYTHON_SOURCES: [&str; 10] = [
    "sys.argv",
    "request.args",
    "request.form",
    "request.values",
    "request.json",
    "request.cookies",
    "request.data",
    "request.headers",
    "request.GET",
    "request.POST",
];

const JS_SOURCES: [&str; 8] = [
    "req.query",
    "req.body",
    "req.params",
    "req.headers",
    "req.cookies",
    "location.search",
    "location.hash",
    "process.argv",
];

/// Calls whose result is safe to use, such as number conversions and escaping.
const CLEANERS: [&str; 14] = [
    "int",
    "float",
    "bool",
    "len",
    "shlex.quote",
    "escape",
    "html.escape",
    "markupsafe.escape",
    "parseInt",
    "parseFloat",
    "Number",
    "Boolean",
    "encodeURIComponent",
    "DOMPurify.sanitize",
];

pub fn scan(root: Node, src: &str, python: bool) -> Vec<Finding> {
    let mut scopes = vec![root];
    collect_functions(root, &mut scopes);
    let mut findings = Vec::new();
    for scope in scopes {
        let mut scanner =
            Scanner { src, python, tainted: HashSet::new(), opened: Vec::new(), scope, findings };
        scanner.visit(scope);
        scanner.report_open_files();
        findings = scanner.findings;
    }
    findings.sort_by_key(|f| f.line);
    findings
}

fn collect_functions<'t>(node: Node<'t>, scopes: &mut Vec<Node<'t>>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if FUNCTIONS.contains(&child.kind()) {
            scopes.push(child);
        }
        collect_functions(child, scopes);
    }
}

struct Scanner<'a, 't> {
    src: &'a str,
    python: bool,
    scope: Node<'t>,
    tainted: HashSet<&'a str>,
    /// Variables that hold an open file, with the line where it was opened.
    opened: Vec<(&'a str, usize)>,
    findings: Vec<Finding>,
}

impl<'a, 't> Scanner<'a, 't> {
    fn text(&self, node: Node) -> &'a str {
        &self.src[node.byte_range()]
    }

    fn report(&mut self, kind: &str, node: Node, message: String) {
        self.findings.push(Finding {
            kind: kind.to_string(),
            line: node.start_position().row + 1,
            message,
        });
    }

    fn visit(&mut self, node: Node<'t>) {
        if node != self.scope && FUNCTIONS.contains(&node.kind()) {
            return;
        }
        // Children first, so `x = f(x)` checks the call before `x` changes.
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.visit(child);
        }
        match node.kind() {
            "assignment" | "assignment_expression" => {
                self.assign(node.child_by_field_name("left"), node.child_by_field_name("right"));
            }
            "variable_declarator" => {
                self.assign(node.child_by_field_name("name"), node.child_by_field_name("value"));
            }
            "augmented_assignment" | "augmented_assignment_expression" => {
                let left = node.child_by_field_name("left");
                let right = node.child_by_field_name("right");
                if let (Some(left), Some(right)) = (left, right) {
                    if self.is_tainted(right) {
                        self.tainted.insert(self.text(left));
                    }
                    self.check_html(left, right);
                }
            }
            "call" | "call_expression" | "new_expression" => self.check_call(node),
            _ => {}
        }
    }

    fn assign(&mut self, left: Option<Node<'t>>, right: Option<Node<'t>>) {
        let (Some(left), Some(right)) = (left, right) else {
            return;
        };
        self.check_html(left, right);
        let name = self.text(left);
        if self.is_tainted(right) {
            self.tainted.insert(name);
        } else {
            self.tainted.remove(name);
        }
        if left.kind() == "identifier" && self.opens_file(right) {
            self.opened.push((name, right.start_position().row + 1));
        }
    }

    // ---- outside input ----

    fn is_tainted(&self, node: Node) -> bool {
        let text = self.text(node);
        match node.kind() {
            "identifier" => return self.tainted.contains(text),
            "attribute" | "member_expression" | "subscript" | "subscript_expression" => {
                let sources: &[&str] = if self.python { &PYTHON_SOURCES } else { &JS_SOURCES };
                let is_source = |s: &str| {
                    text.strip_prefix(s).is_some_and(|rest| {
                        !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                    })
                };
                if sources.iter().any(|s| is_source(s)) {
                    return true;
                }
            }
            "call" | "call_expression" => {
                let callee = node.child_by_field_name("function").map_or("", |f| self.text(f));
                if CLEANERS.contains(&callee) {
                    return false;
                }
                if self.python && callee == "input" {
                    return true;
                }
            }
            kind if FUNCTIONS.contains(&kind) => return false,
            _ => {}
        }
        let mut cursor = node.walk();
        let found = node.named_children(&mut cursor).any(|child| self.is_tainted(child));
        found
    }

    fn check_html(&mut self, left: Node, right: Node) {
        let property = left.child_by_field_name("property").map(|p| self.text(p));
        if !self.python
            && matches!(property, Some("innerHTML" | "outerHTML"))
            && self.is_tainted(right)
        {
            self.report("taint", left, format!("outside input is written to {}", self.text(left)));
        }
    }

    fn check_call(&mut self, node: Node<'t>) {
        let callee = node
            .child_by_field_name("function")
            .or_else(|| node.child_by_field_name("constructor"));
        let (Some(callee), Some(arguments)) = (callee, node.child_by_field_name("arguments"))
        else {
            return;
        };
        let name = self.text(callee);
        if name == "open" && self.python && self.reads_and_drops(node) {
            self.report("resource-leak", node, "file is opened but never closed".to_string());
        }
        let Some(first) = arguments.named_child(0) else {
            return;
        };
        let last = name.rsplit('.').next().unwrap_or(name);
        let dangerous = if self.python {
            match name {
                "eval"
                | "exec"
                | "os.system"
                | "os.popen"
                | "pickle.loads"
                | "render_template_string" => true,
                // A list of arguments never goes through a shell.
                _ if name.starts_with("subprocess.") => {
                    first.kind() != "list" && self.text(arguments).contains("shell=True")
                }
                _ => matches!(last, "execute" | "executemany") && name != last,
            }
        } else {
            matches!(name, "eval" | "Function" | "exec" | "execSync" | "document.write")
                || matches!(name, "child_process.exec" | "child_process.execSync")
                || (last == "query" && name != last)
        };
        if dangerous && self.is_tainted(first) {
            self.report("taint", node, format!("outside input reaches {name}()"));
        }
    }

    // ---- files left open ----

    fn opens_file(&self, value: Node) -> bool {
        let callee = value.child_by_field_name("function").map(|f| self.text(f));
        match callee {
            Some("open") => self.python,
            Some("fs.openSync" | "openSync") => !self.python,
            _ => false,
        }
    }

    /// True for `open(path).read()`, where nothing keeps the file to close it.
    fn reads_and_drops(&self, call: Node) -> bool {
        call.parent().is_some_and(|p| {
            p.kind() == "attribute"
                && p.child_by_field_name("attribute").is_some_and(|a| self.text(a) != "close")
        })
    }

    fn report_open_files(&mut self) {
        let body = self.text(self.scope);
        for (name, line) in std::mem::take(&mut self.opened) {
            // Handing the file to someone else moves the duty to close it.
            let handled = [
                format!("{name}.close("),
                format!("closeSync({name}"),
                format!("return {name}\n"),
                format!("return {name};"),
                format!("yield {name}"),
                format!("with {name}"),
                format!("closing({name}"),
                format!("= {name}\n"),
            ];
            let ends_with_return = body.trim_end().ends_with(&format!("return {name}"));
            if !ends_with_return && !handled.iter().any(|h| body.contains(h.as_str())) {
                self.findings.push(Finding {
                    kind: "resource-leak".to_string(),
                    line,
                    message: format!("`{name}` is opened but never closed"),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::parse::{parse, Lang};

    fn lines(source: &str, lang: Lang) -> Vec<(String, usize)> {
        let file = parse(source, lang).unwrap();
        file.findings.into_iter().map(|f| (f.kind, f.line)).collect()
    }

    #[test]
    fn python_taint_follows_assignments_and_stops_at_cleaners() {
        let src = "def a():\n    x = input()\n    y = 'ls ' + x\n    os.system(y)\n\ndef b():\n    x = int(input())\n    os.system(str(x))\n\ndef c(cur):\n    cur.execute('select ?', request.args['q'])\n    cur.execute('select ' + request.args['q'])\n    subprocess.run(['ls', request.args['q']])\n\ndef d():\n    x = input()\n    x = 'safe'\n    eval(x)\n";
        assert_eq!(lines(src, Lang::Python), [("taint".into(), 4), ("taint".into(), 12)]);
    }

    #[test]
    fn js_taint() {
        let src = "function a(req) {\n  const id = req.params.id;\n  db.query(`select ${id}`);\n  db.query('select ?', id);\n  el.innerHTML = req.body.text;\n  el.innerHTML = encodeURIComponent(req.body.text);\n}\n";
        assert_eq!(lines(src, Lang::JavaScript), [("taint".into(), 3), ("taint".into(), 5)]);
    }

    #[test]
    fn open_files() {
        let src = "def a(p):\n    f = open(p)\n    return f.read()\n\ndef b(p):\n    f = open(p)\n    f.close()\n\ndef c(p):\n    with open(p) as f:\n        return f.read()\n\ndef d(p):\n    return open(p).read()\n\ndef e(p):\n    f = open(p)\n    return f\n";
        let expected = [("resource-leak".into(), 2), ("resource-leak".into(), 14)];
        assert_eq!(lines(src, Lang::Python), expected);
    }
}
