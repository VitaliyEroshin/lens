# Lens

Lens is a Rust library and CLI for measuring Python, C++ and Rust snapshots.
The binary reads UTF-8 files or directories and emits JSON. It runs locally
without Python. From the repository root, use a recent stable Rust toolchain.

```sh
cargo build --release --locked
./target/release/lens tests/fixtures/mixed
./target/release/lens --summary tests/fixtures
./target/release/lens --summary src
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Rust source lines are limited to 80 characters. The test suite also checks
comments and literals that rustfmt leaves unchanged.

Use `--python-only` to restrict a snapshot to Python files.
The CLI analyzes files in parallel and emits them in sorted path order.
Use `RAYON_NUM_THREADS=1 ./target/release/lens --summary PATH` for a
single-worker run or set a limit when running multiple Lens processes.
An individual file is analyzed serially.

Directory traversal skips symlinks, Git metadata,
virtual environments named `.venv`, Python caches and Cargo target directories.
It accepts `.rs`, `.py`, `.cpp`, `.cc`, `.cxx`, `.h`, `.hh`, `.hpp` and `.hxx`.
An unreadable file or syntax error stops the snapshot with a diagnostic.
Tree-sitter checks grammar, with an additional check for empty Python suites.
It does not compile programs or preprocess C++.

## Repeated snapshots

Pass the same cache directory to reuse per-file IR across runs.
The directory can be shared by parallel workers. Cache entries are keyed by
source bytes, language, extraction code and Cargo.lock. Changing a formula
in `metrics.rs` reuses the same facts. Lens reads the file
on each run, so edits with unchanged size and timestamps are detected.
A rename reuses the measurements with the current path. Corrupt entries
are rebuilt. The cache grows with distinct versions and can be removed between
runs. Without `--cache-dir`, the CLI writes no cache.

```sh
./target/release/lens --summary --cache-dir target/lens-cache tests/fixtures
```

For successive revisions of one file, give `--checkpoints` the paths in
chronological order. It writes one full JSON report per line, preserving
the input paths. An error stops the sequence after earlier reports have
been flushed. This mode is independent of the disk cache.

```sh
./target/release/lens --checkpoints c01/workspace/solution.py c02/workspace/solution.py
```

The Rust API exposes `cache::Cache` and `RevisionAnalyzer`. The latter keeps
one previous source and tree, describes the changed span between the common
prefix and suffix to Tree-sitter, then recomputes measurements on the resulting
tree. Switching languages starts a fresh parse.

## Library

```rust
use lens::{Analyzer, Language, metrics, summarize};

let mut analyzer = Analyzer::default();
let file = analyzer.analyze("f.py", Language::Python, "def f(x): return x + 1")?;
assert_eq!(metrics::cc(&file.functions[0]), 1);
let files = [file];
assert_eq!(metrics::exceptions_verbosity(&files), Some(0.0));
let summary = summarize(&files);
assert_eq!(summary.functions, 1);
Ok::<(), String>(())
```

`Analyzer::analyze` and `RevisionAnalyzer::analyze` return [IR](src/ir.rs).
The [frontend](src/frontend/mod.rs) builds a [control-flow graph](src/frontend/cfg.rs)
directly for each supported function. Node IDs index `cfg.nodes`. Variable IDs
index `cfg.locals` and exclude parameters. Node spans are byte ranges into
the normalized source. An empty function has a graph with no entry.
Unsupported control flow yields `cfg: None`.

[Structural metrics](src/metrics.rs) read facts without running data-flow
analysis. [Liveness](src/metrics/liveness.rs) runs on demand and returns
counts over reachable nodes. Reuse its result for several measurements.

```rust
use lens::{Analyzer, Language, metrics};

let source = "fn f() -> i32 { let x = 1; x }";
let file = Analyzer::default().analyze("f.rs", Language::Rust, source)?;
let f = &file.functions[0];
assert_eq!(metrics::cc(f), 1);
if let Some(live) = metrics::liveness(f) {
    assert_eq!(metrics::dead_stores(&live), 0);
    assert_eq!(metrics::live_variable_pressure(&live), Some(0.5));
}
Ok::<(), String>(())
```

Use `metrics::pooled_liveness(&files)` to combine counts across functions.
Both `summarize` and `report::Report::new` include liveness. The full report
uses the same results for per-function metrics and snapshot totals.
Serializing the IR directly preserves the graphs for later measurements.
The CLI reports retain the derived `state` fields and omit graphs.

To add a metric based on existing facts, write a function in `metrics.rs`,
test it with a small IR in `tests/metrics.rs` and add it to the relevant
output in [report.rs](src/report.rs).

Reuse one analyzer across files. The full report includes the summary, each
relative path, and named functions with one-based source ranges. The
`--summary` flag emits just the same pooled summary. Undefined ratios are null.

## Structural measurements

- `loc` counts physical lines. `sloc` counts lines with tokens outside
  comments and Python docstrings. Nested named functions own their own tokens.
- `code_chars` counts non-whitespace Unicode characters in those tokens.
  `signature_chars` stops before the Python colon, C++ initializer list or
  body. `body_chars` is the remainder. Snapshot means give each function
  equal weight. Signature share pools characters before division.
- `cc` starts at one and counts syntax decisions, including short-circuit
  operators, conditional expressions, handlers and comprehension clauses.
  Unconditional C++ for loops add a loop but no decision. Lambda internals
  contribute to enclosing text size and are excluded from decision counts.
- `loops`, `loop_depth`, `calls` and `exits` count syntactic constructs.
  Exits include returns, raises, throws, breaks and continues. Decision,
  call and exit densities use summed function SLOC.
- `complex_function_share` counts functions with CC above 10 divided by the
  number of functions. `erosion` weights that fraction by CC × √SLOC.
- `exceptions_sloc` counts lines in exception headers, raises and throws.
  `exceptions_verbosity` divides by file SLOC across the snapshot.

## Rust

Lens reads source before macro expansion. It counts named functions with a
body, including methods and trait defaults. Inline modules, traits and impl
types qualify names. Closure bodies contribute text but no decisions, calls
or exits to the enclosing function. Macro invocations are not calls.

Each non-wildcard match arm contributes one decision, plus one per guard.
`if`, `let ... else`, `for`, `while`, `&&`, `||` and `?` add decisions.
An unconditional `loop` adds a loop only. Propagation with `?` counts as a
possible exit. Tail expressions are implicit returns and add no exit.
Rust has no exception syntax counted by `exceptions_sloc`. Its zero value
does not measure how much code handles errors.

Rust flow analysis supports direct bindings, assignments, statement-level
branches and loops. For a standalone `?` expression or a direct initializer
like `let x = read()?`, only success reaches the next node. Nested propagation,
pattern conditions, match, macros, closures and shadowed locals can leave
`state` unavailable.

## Local state

The control-flow graph models statements, branch conditions, loop edges,
breaks, continues and early exits. Range iteration has separate setup and
target binding nodes. Each C++ declarator has a separate node. For each
reachable node, backward iteration solves the following equations to a fixed point.

```text
live_out[s] = union(live_in[t] for t in successors[s])
live_in[s]  = uses[s] ∪ (live_out[s] − definitions[s])
```

- `live_variable_pressure` averages the size of live_out across reachable nodes.
- `branch_state_pressure` averages the size of live_in ∩ live_out across
  reachable branch tests, including Rust propagation. Line wrapping has no weight.
- `dead_stores` counts local definitions whose value is absent from live_out.
  An unused value can still have side effects during initialization.

The analysis tracks direct local names, excluding parameters. It approximates
expressions at statement granularity and omits alias analysis, indirect reads,
destructors, exception edges and interprocedural effects. Unsupported constructs
such as try, switch, match, nested functions, lambdas, comprehensions, and
repeated C++ local names can produce `state: null`. A depth limit protects
the recursive CFG builder. Check `state_functions` against `functions` before
comparing snapshots. Only measured functions contribute to state totals.

## Historical reports

The Python prototype and its documentation are available at Git commit
`ff3a526`. The native report currently omits clone detection, script
reachability, indentation, expression wrapping, lexical def-use percentiles
and the prototype's extra style profiles.
