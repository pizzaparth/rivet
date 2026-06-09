//! Runs the real binary on copies of the fixture repositories.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary copy of a fixture, removed when the test ends.
struct Repo(PathBuf);

impl Repo {
    fn new(fixture: &str, test: &str) -> Repo {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
        let target = std::env::temp_dir().join(format!("rivet-{test}-{}", std::process::id()));
        copy(&source, &target);
        Repo(target)
    }

    fn output(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rivet"))
            .arg("-C")
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> String {
        let output = self.output(args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.run(&[args, &["--json"]].concat())).unwrap()
    }

    fn git(&self, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn names(value: &serde_json::Value) -> Vec<&str> {
    value.as_array().unwrap().iter().map(|v| v["name"].as_str().unwrap()).collect()
}

#[test]
fn index_reuses_unchanged_files() {
    let repo = Repo::new("shop", "index");
    assert!(repo.run(&["index"]).contains("4 parsed, 0 unchanged"));
    assert!(repo.run(&["index"]).contains("0 parsed, 4 unchanged"));
}

#[test]
fn python_call_graph() {
    let repo = Repo::new("shop", "calls");
    let calls = repo.json(&["calls", "checkout"]);
    assert_eq!(names(&calls), ["Base.describe", "save_order", "Cart.total"]);
    let callers = repo.json(&["callers", "discounted"]);
    assert_eq!(names(&callers), ["Cart.total"]);
    let route = repo.json(&["path", "checkout", "round_money"]);
    assert_eq!(
        route,
        serde_json::json!(["Cart.checkout", "Cart.total", "discounted", "round_money"])
    );
}

#[test]
fn typescript_call_graph() {
    let repo = Repo::new("web", "ts");
    let calls = repo.json(&["calls", "App"]);
    assert_eq!(names(&calls), ["Router", "Title"]);
    assert_eq!(names(&repo.json(&["callers", "renderPage"])), ["Router.dispatchAll"]);
    assert_eq!(names(&repo.json(&["callers", "normalizePath"])), ["renderPage", "Router.add"]);
}

#[test]
fn cycles_and_debt() {
    let repo = Repo::new("shop", "cycles");
    let cycles = repo.json(&["cycles"]);
    assert_eq!(cycles["imports"], serde_json::json!([["shop/cart.py", "shop/store.py"]]));
    assert!(cycles["calls"].as_array().unwrap().contains(&serde_json::json!(["factorial"])));
    let debt = repo.json(&["debt"]);
    let unused = names(&debt["unused"]);
    assert!(unused.contains(&"_forgotten"));
    assert!(!unused.contains(&"Cart.label"));
}

#[test]
fn unknown_names_fail_with_a_message() {
    let repo = Repo::new("shop", "unknown");
    let output = repo.output(&["callers", "nope"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("nothing named `nope`"));
}

#[test]
fn hotspots_use_git_history() {
    let repo = Repo::new("shop", "hotspots");
    repo.git(&["init", "-q"]);
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "one"]);
    let cart = repo.0.join("shop/cart.py");
    fs::write(&cart, fs::read_to_string(&cart).unwrap() + "\n\nEXTRA = 1\n").unwrap();
    repo.git(&["commit", "-qam", "two"]);

    let rows = repo.json(&["hotspots"]);
    assert_eq!(rows[0]["module"], "shop/cart.py");
    assert_eq!(rows[0]["commits"], 2);
    assert_eq!(rows[0]["owner"], "Ana");
    assert!(repo.run(&["owners", "cart"]).contains("100%"));
}
