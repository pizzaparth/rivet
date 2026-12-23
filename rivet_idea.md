# Rivet

**Niche:** Compilers, Static Analysis, Software Architecture, Graph
Theory, Developer Infrastructure

**Objective:** A source-code intelligence platform that understands the
architecture, dependencies, execution structure, evolution, and
technical characteristics of large software repositories.

## Project requirements

### 1. Universal Code Parser

-   Parse multiple programming languages.
-   Generate abstract syntax trees.
-   Build symbol tables.
-   Identify functions, classes, variables, interfaces, and modules.
-   Support incremental parsing.

### 2. Code Graph Engine

-   Represent functions, classes, files, modules, and packages as nodes.
-   Represent dependencies, inheritance, calls, and imports as edges.
-   Support graph traversal and relationship queries.

### 3. Call Graph Analysis

-   Identify function-to-function calls.
-   Track execution paths.
-   Detect recursive dependencies.
-   Identify unreachable functions.
-   Analyze cross-module communication.

### 4. Dependency Intelligence

-   Detect circular dependencies.
-   Identify highly coupled modules.
-   Detect architectural bottlenecks.
-   Visualize dependency hierarchies.
-   Track transitive dependencies.

### 5. Code Evolution Engine

-   Integrate with Git.
-   Track file-level changes and commit history.
-   Identify frequently modified modules.
-   Detect architectural changes.
-   Map contributors to code ownership.

### 6. Technical Debt Detection

-   Detect duplicated code.
-   Identify excessively complex functions.
-   Calculate cyclomatic complexity.
-   Detect oversized classes.
-   Identify dependency violations.
-   Detect dead code and unused symbols.

### 7. Architecture Reconstruction

-   Infer software architecture.
-   Identify architectural layers.
-   Detect design patterns.
-   Discover module boundaries.
-   Identify violations of architectural rules.

### 8. Static Analysis Engine

-   Type, data-flow, and control-flow analysis.
-   Taint analysis.
-   Resource leak detection.
-   Potential memory-safety issue detection.

### 9. Semantic Code Search

-   Search for functions by behavior rather than names.
-   Search for implementation patterns.
-   Find similar functions.
-   Locate implementations of particular algorithms.
-   Support structural and semantic queries.

### 10. CodeDNA Query Language

Create a dedicated language for querying source-code structures. Example
queries: - Find all functions that call a particular database method. -
Find all modules with circular dependencies. - Find functions with high
complexity and high modification frequency.

### 11. Repository Intelligence Dashboard

-   Interactive dependency graphs and call graphs.
-   Module complexity maps.
-   Code evolution timelines.
-   Architectural heatmaps.
-   Technical debt reports.

### 12. Plugin Architecture

-   Language-specific parser plugins.
-   Custom static-analysis rules.
-   Export APIs.
-   Custom graph algorithms.
-   IDE integration.

## Zero-cost constraint

Use open-source parsers, compilers, graph libraries, and local
execution. Keep the core graph construction, analysis algorithms, query
engine, and repository model as your own implementation. No paid
code-analysis APIs or hosted indexing services.
