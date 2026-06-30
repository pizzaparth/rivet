# Rivet: development plan

Rivet is a personal hobby project by Parth Pancholi. It reads a source repository,
builds a graph of its code, and answers questions about it from the command line or
a local dashboard.

This file is the working plan. Tasks are ticked as they are finished.

## Ground rules

- **Lightweight.** One small binary, few dependencies, no services to run.
- **Functional.** Each phase ends with something that can be used.
- **Local and free.** No paid APIs, no hosted indexing, no telemetry.
- **Own core.** The graph, the analysis algorithms, the query language and the
  repository model are written in this repo. Libraries handle parsing and plumbing.

## Stack

| Part | Choice | Reason |
|---|---|---|
| Core | Rust | Single fast binary, good fit for syntax trees |
| Parsing | tree-sitter | Several languages behind one API, tolerates broken code |
| Languages | Python, JavaScript, TypeScript | Common, and similar enough to share logic |
| Index | One JSON file, `.rivet/index.json` | No database needed at this size |
| Git data | The installed `git` command | Avoids linking a Git library |
| CLI | `clap` | Standard argument parsing and help text |
| Server | `tiny_http` | Small, no async runtime |
| Dashboard | Plain HTML, CSS and JS, embedded in the binary | No frontend build step |
| Search | TF-IDF over names, comments and code words | Runs locally with no model download |

## Layout

```
src/
  main.rs       command-line entry point
  model.rs      files, symbols, and the saved index
  parse.rs      tree-sitter parsing for each language
  index.rs      walking the repo, incremental updates, saving and loading
  graph.rs      nodes, edges, traversal, cycle detection
  analyze.rs    complexity, coupling, duplicates, dead code
  history.rs    churn, owners, timeline
  query.rs      CodeDNA lexer, parser and evaluator
  search.rs     search by behaviour
  rules.rs      rivet.toml rules and layers
  scan.rs       leak and taint checks
  server.rs     local dashboard server
ui/             dashboard files, embedded at compile time
site/           landing page (React, Vite, Three.js)
tests/          end-to-end tests and small fixture repos
```

## Build order

### Phase 1: Parse and index

Goal: `rivet index .` turns a repository into a saved list of files and symbols.

1. Walk the repository and respect `.gitignore`.
2. Pick a grammar from the file extension and parse the file.
3. Extract functions, methods, classes and interfaces with their line ranges.
4. Extract imports and call sites, keeping the enclosing function of each call.
5. Hash each file. On the next run, parse only the files whose hash changed.
6. Save everything to `.rivet/index.json`.

Tasks:

- [x] Project scaffold and CLI skeleton
- [x] Data model
- [x] Python extractor
- [x] JavaScript and TypeScript extractor
- [x] Incremental indexing
- [x] `rivet index` and `rivet stats`

### Phase 2: Graph and analysis

Goal: answer "what depends on this?" and "what is wrong here?".

1. Store nodes in a `Vec` and refer to them by integer ID. Edges are typed:
   contains, imports, calls, inherits.
2. Resolve imports to files, then calls to symbols. Look in the same class first,
   then the same file, then imported names, then a unique match in the repository.
3. Find cycles with Tarjan's strongly connected components algorithm.
4. Compute cyclomatic complexity during parsing by counting branches.
5. Compute fan-in and fan-out per module, plus transitive dependencies.
6. Find functions that nothing calls, skipping likely entry points.
7. Find duplicates by hashing normalised function bodies.

Tasks:

- [x] Graph structure and traversal
- [x] Import and call resolution
- [x] Cycles and recursion
- [x] Coupling and transitive dependencies
- [x] Dead code, duplicates and oversized classes
- [x] `rivet cycles`, `rivet deps`, `rivet callers`, `rivet path`, `rivet debt`

### Phase 3: Git history

Goal: show which parts of the code move the most, and who works on them.

1. Read `git log --numstat` once and parse it.
2. Count commits and changed lines per file. This is the churn value.
3. Work out the main contributor of each file.
4. Group activity by month for the timeline.
5. Rank hotspots by complexity multiplied by churn.

Tasks:

- [x] Log parser
- [x] Churn and ownership
- [x] Monthly timeline
- [x] `rivet hotspots` and `rivet owners`

### Phase 4: CodeDNA

Goal: a small, readable language for asking questions about code.

```
functions where complexity > 10 and churn > 5
functions where calls "db.query"
modules where in_cycle
classes where lines > 200 sort by lines desc limit 10
```

1. Write a lexer that produces tokens with positions.
2. Write a recursive-descent parser that builds a small syntax tree. Support `and`,
   `or`, `not`, parentheses, comparisons, `sort by` and `limit`.
3. Evaluate the tree against the graph.
4. Point at the exact column when a query has a mistake.

Tasks:

- [x] Lexer and parser
- [x] Evaluator
- [x] Clear error messages
- [x] `rivet query`, with `--json` output

### Phase 5: Search, rules and light static checks

Goal: find code by what it does, and keep the architecture tidy.

1. Split identifiers into words, so `parseHttpHeader` becomes `parse http header`.
2. Rank functions with TF-IDF and cosine similarity. Reuse the same vectors to find
   similar functions.
3. Infer layers from the direction of dependencies.
4. Read `rivet.toml`, which can define forbidden dependencies, limits, and custom
   rules written as CodeDNA queries.
5. Flag files opened without being closed, and user input that reaches a dangerous
   call within the same function.

Tasks:

- [x] `rivet search` and `rivet similar`
- [x] `rivet layers`
- [x] `rivet check`, with a failing exit code for CI
- [x] Resource leak and taint checks

### Phase 6: Dashboard

Goal: `rivet serve` opens a local page that makes the graph easy to explore.

1. Serve a small JSON API on `127.0.0.1` only.
2. Draw the module graph on a canvas with a force layout. Click a module to open its
   functions. Mark cycles in red.
3. Draw a treemap where size is lines of code and colour is hotspot score.
4. Show the monthly timeline and the technical debt report.
5. Keep a CodeDNA query bar visible at the top.

Tasks:

- [x] API
- [x] Graph view and detail panel
- [x] Heatmap
- [x] Timeline and debt report
- [x] Query bar

### Phase 7: README and landing page

Goal: explain the project well to someone who has never seen it.

Tasks:

- [x] README with install steps, commands and examples
- [x] Landing page in `site/`, frontend only, with its own visual identity
- [x] Check the page on desktop and mobile widths

### Phase 8: Release

Goal: publish v0.1.0.

Tasks:

- [x] All tests, `clippy` and `rustfmt` pass
- [x] Try Rivet on a real open-source repository
- [x] Tag `v0.1.0` and publish a GitHub release with a binary

### Phase 9: Landing page redesign

Goal: replace the first page with one that is worth showing to people.

The page opens on a slab of steel cut from Flask's own files. Scrolling takes it apart,
draws the imports, colours each file by risk, and pulls one out. The colours follow
heated steel: straw, bronze, purple, blue.

Tasks:

- [x] React and Vite project in `site/`
- [x] Scroll-driven 3D slab built from real Flask data
- [x] Question explorer over real functions
- [x] Dashboard and terminal sections
- [x] Check phone and desktop widths, frame rate and reduced motion

### Phase 10: One look for the site and the dashboard

Goal: the dashboard uses the same steel, type and colours as the landing page, and the
landing page opens with more energy.

Tasks:

- [x] Dashboard restyled: files are riveted blocks, functions are rivets, colour means risk
- [x] Mona Sans built into the binary, so the dashboard still works offline
- [x] Graph layout can no longer diverge, which used to freeze the page on very large projects
- [x] New hero: one metal piece per function around a molten core, landing in its file on scroll
- [x] Scroll story rebuilt: the same pieces become file clusters, linked threads, a risk mountain, and a pulled file
- [x] Liquid metal shader behind the dashboard screenshot
- [x] New dashboard screenshot for the site and README

## Parked ideas

These are in the original idea file and can come after the first release:

- Editor integration through a language server
- WebAssembly plugins for more languages
- Data-flow analysis across functions
- Search with a local embedding model
- Design pattern detection
- Memory-safety checks, once a language that needs them is supported

## Progress log

| Date | Work |
|---|---|
| 2026-12-23 | Plan written |
| 2026-12-23 | Phases 1 to 3: parser, index, code graph, analysis and Git history. Tried on Flask, Express and Zustand |
| 2026-12-23 | Phases 4 and 5: CodeDNA, search, layers, `rivet.toml` rules and static checks |
| 2026-12-23 | Phase 6: dashboard with graph, heatmap, timeline, debt report and question bar |
| 2026-12-23 | Phase 7: README and landing page, checked at desktop and phone widths |
| 2026-12-23 | Phase 8: tried on Django (2,986 files, indexed in under a second), released v0.1.0 |
| 2026-12-23 | Phase 9: landing page rebuilt with React and Three.js |
| 2026-12-23 | Phase 10: dashboard restyled to match the site, new hero, liquid band |
| 2026-12-23 | Released v0.1.1 with the new dashboard and the large-graph fix |
| 2026-12-23 | Scroll story rebuilt so one set of pieces changes shape all the way down |
