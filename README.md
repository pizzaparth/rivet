# Rivet

See what holds your code together.

Rivet reads a repository and maps how every file, class and function depends on the
rest. Ask it questions from the terminal, or explore the map in your browser. Everything
runs on your computer.

![The Rivet dashboard showing the Flask repository](site/public/dashboard.jpg)

## Install

You need [Rust](https://rustup.rs) and Git.

```sh
cargo install --git https://github.com/pizzaparth/rivet
```

Ready-made macOS binaries are on the
[releases page](https://github.com/pizzaparth/rivet/releases).

## Quick start

```sh
cd your-project
rivet serve --open     # explore the map in your browser
rivet hotspots         # complicated files that change often
rivet query 'functions where complexity > 10 sort by churn'
```

The first command builds an index in `.rivet/`. After that, Rivet only reads the files
that changed.

Rivet understands Python, JavaScript and TypeScript, including JSX and TSX.

## Commands

| Command | What it tells you |
|---|---|
| `rivet index` | Builds or refreshes the index |
| `rivet stats` | Files, lines and symbols, by language and kind |
| `rivet deps [file]` | What a file needs and what needs it. Without a file, ranks every module |
| `rivet callers <name>` | Every place that calls a function |
| `rivet calls <name>` | Everything a function calls |
| `rivet path <from> <to>` | The shortest route between two functions or two files |
| `rivet cycles` | Import loops and recursive functions |
| `rivet hotspots` | Files ranked by complexity multiplied by number of commits |
| `rivet owners [text]` | Who has worked on each file the most |
| `rivet debt` | Complex functions, large classes, copied code and unused code |
| `rivet layers` | The layers your folders fall into |
| `rivet search <words>` | Functions that match a plain description |
| `rivet similar <name>` | Functions that resemble another one |
| `rivet query <question>` | Anything you can ask in CodeDNA |
| `rivet scan` | Files left open, and user input that reaches a dangerous call |
| `rivet check` | Whether the code follows the rules in `rivet.toml` |
| `rivet serve` | Opens the dashboard at `http://127.0.0.1:4747` |

These options work with every command:

- `-C <folder>` looks at another repository
- `-n <number>` changes how many rows are shown
- `--json` prints JSON for scripts

When a name exists in several places, write it as `path/to/file.py:Class.method`.

## CodeDNA

CodeDNA is a small language for asking about code. A question names what you want, then
filters it, sorts it and limits it:

```
functions where complexity > 10 and churn > 5
functions where calls "db.query" and not test
functions where reaches "send_email" sort by lines desc limit 10
classes where inherits "Base" or lines > 300
modules where in_cycle and fan_in > 3
```

**Start with** `functions`, `methods`, `classes`, `interfaces`, `variables` or `modules`.

| Part | Words |
|---|---|
| Text | `name`, `path`, `language`, `owner` with `=`, `!=` or `contains` |
| Numbers | `complexity`, `lines`, `params`, `churn`, `callers`, `callees`, `fan_in`, `fan_out` |
| Relations | `calls`, `called_by`, `reaches`, `imports`, `imported_by`, `inherits` |
| Flags | `in_cycle`, `recursive`, `unused`, `duplicated`, `exported`, `documented`, `test` |

Combine conditions with `and`, `or`, `not` and parentheses. If a question has a mistake,
Rivet points at it:

```
unknown word `size`
  functions where size > 3
                  ^
```

## Rules

Put a `rivet.toml` in your repository, then run `rivet check`. It exits with an error when
a rule is broken, so it fits into a CI job.

```toml
[limits]
complexity = 15      # per function
class_lines = 400
cycles = 0           # import loops allowed
findings = 0         # results of `rivet scan` allowed

[[forbid]]
from = "src/ui"
to = "src/db"
reason = "the interface goes through the service layer"

[[rule]]
name = "Shared helpers need a comment"
query = "functions where callers > 10 and not documented"
```

## Dashboard

`rivet serve` opens a page that only your computer can reach.

- **Graph** shows modules and their imports. Open a module to see how its functions call
  each other, or drag the date back to watch the project grow.
- **Heatmap** shows where complicated code changes often.
- **Timeline** shows commits, new files and contributors for each month.
- **Debt** lists code that could use some care.

The bar at the top takes CodeDNA or plain words. Press `/` to jump to it.

## How it works

1. [tree-sitter](https://tree-sitter.github.io) turns each file into a syntax tree.
2. Rivet collects symbols, imports and calls, and works out what each name refers to.
3. The result is a graph. Cycles, layers, routes and coupling are all questions about it.
4. `git log` adds how often each file changes, and who changes it.

The graph, its algorithms, the search and the query language are written from scratch in
this repository. The plan and progress are in [dev.md](dev.md).

## Development

```sh
cargo test
cargo run -- -C path/to/a/repo serve
```

The landing page is in `site/`. It uses React, Three.js and Motion:

```sh
cd site
npm install
npm run dev
```

---

A hobby project by Parth Pancholi.
