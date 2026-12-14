# Lens

Lens is a Rust library and CLI for measuring Python and C++ source snapshots.
The binary reads UTF-8 files or directories and emits JSON. It runs locally
without Python. From the repository root, use a recent stable Rust toolchain.

```sh
cargo build --release --locked
./target/release/lens tests/fixtures/mixed
./target/release/lens --summary tests/fixtures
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
It accepts `.py`, `.cpp`, `.cc`, `.cxx`, `.h`, `.hh`, `.hpp` and `.hxx`.
An unreadable file or syntax error stops the snapshot with a diagnostic.
Tree-sitter checks grammar, with an additional check for empty Python suites.
It does not compile programs or preprocess C++.

## Repeated snapshots

Pass the same cache directory to reuse complete file measurements across runs.
The directory can be shared by parallel workers. Cache entries are keyed by
source bytes, language, analyzer sources and Cargo.lock. Lens reads the file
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
use lens::{Analyzer, Language, summarize};

let mut analyzer = Analyzer::default();
let file = analyzer.analyze("f.py", Language::Python, "def f(x): return x + 1")?;
let summary = summarize(&[file]);
assert_eq!(summary.functions, 1);
Ok::<(), String>(())
```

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
  reachable if and loop tests. Line wrapping has no weight.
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
