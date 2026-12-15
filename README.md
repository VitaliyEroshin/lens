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
assert_eq!(metrics::excess_cc_per_sloc(&files), Some(0.0));
let summary = summarize(&files);
assert_eq!(summary.functions, 1);
Ok::<(), String>(())
```

`Analyzer::analyze` and `RevisionAnalyzer::analyze` return [IR](src/ir.rs).
The [frontend](src/frontend/mod.rs) builds a [control-flow graph](src/frontend/cfg.rs)
directly for each supported function. Node IDs index `cfg.nodes`. Variable IDs
index `cfg.locals` and exclude parameters. Node spans are byte ranges into
the normalized source. An empty function has a graph with no entry.
Unsupported control flow yields `cfg: None`. The IR and per-function JSON
include `cfg_error` with the first reason encountered during lowering.
Blocks are lowered backwards, so this need not be the first in source order.
In C++, different IDs may have the same spelling in `cfg.locals`. Bindings
follow lexical visibility, including range initializers and loop scopes.
Same-name declarations in alternate preprocessor arms share an ID when
they belong to the same block. Lens does not evaluate build flags.

Python comprehensions contribute their free reads to the enclosing node.
Iteration targets do not leak. Generator iterables and lambda defaults
are evaluated at creation. C++ explicit value captures read
their inputs at creation. For possible deferred access, Lens excludes
matching local names from data flow, including any shadowed names.
Nested Python functions have their own graphs.

Per-function JSON exposes graph notes as `cfg_notes`. These flag modeling
choices, including excluded names (`escaped_local`), uncertain C++
declarations (`ambiguous_declarator`) and both possible configurations
of preprocessor branches (`conditional_compilation`). A graph may cover
only a subset of a function's local state. Notes are not confidence scores.

For Python and C++ try blocks, `exception` is a possible transfer to a
handler before an assignment commits. Reachability follows all edges.
Liveness propagates handler reads to the incoming state, while new stores
are checked on normal successors. Lens conservatively allows protected
operations to throw and does not infer concrete exception types.
Python else suites execute on normal fallthrough only. Each distinct
continuation through finally gets a separate cleanup path. Defect counts
merge those copies by source span. Context managers can suppress errors.
Generators assume normal resumption after yield. C++ switch dispatch
preserves case fallthrough and goto edges resolve within the function.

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
    assert_eq!(metrics::mean_live_vars(&live), Some(0.5));
}
Ok::<(), String>(())
```

Use `metrics::pooled_liveness(&files)` to combine counts across functions.
Both `summarize` and `report::Report::new` include liveness. The full report
uses the same results for per-function metrics and snapshot totals.
Serializing the IR directly preserves the graphs for later measurements.
The CLI emits derived metrics and omits the graphs.

To add a metric based on existing facts, write a function in `metrics.rs`,
test it with a small IR in `tests/metrics.rs` and add it to the relevant
output in [report.rs](src/report.rs).

Reuse one analyzer across files. The full report includes the summary, each
relative path, and named functions with one-based source ranges. The
`--summary` flag emits just the same pooled summary. Undefined ratios are null.

## Measurements

The full report contains `summary` and per-file function records. The
summary counts `files`, `loc` (physical lines), `sloc`, `functions`, and
`state_functions` (functions with a supported CFG). Check the last two
before comparing local-state metrics. Undefined values are null.

| Metric | Definition |
| --- | --- |
| `sloc` | Lines with code tokens, excluding comments and Python docstrings. |
| `exceptions_verbosity` | Exception syntax lines divided by file SLOC. |
| `expression_wrap_rate` | Expression continuation lines divided by file SLOC. |
| `body_chars` | Non-whitespace Unicode characters after the signature. The summary reports `mean_body_chars` across functions. |
| `cc` | One plus the number of syntax decisions in a function. |
| `mean_nesting_depth` | Sum of structural depths divided by function SLOC. |
| `mean_live_vars` | Average number of live local values after a reachable CFG node. |
| `mean_var_usage_span` | Average distance in code lines between a local’s first and last reachable read. |
| `decisions_per_sloc` | Total decisions divided by summed function SLOC. |
| `linear_function_ratio` | Fraction of functions with CC equal to one. |
| `excess_cc_per_sloc` | Sum of max(CC − 10, 0) divided by total file SLOC. |

The two line rates pool distinct lines per file across the snapshot.
File and function records expose the numerators as `exceptions_sloc`
and `expression_wrap_sloc`. A line can contribute to both counts.

Exception syntax covers try, catch, except and finally headers plus
raise and throw statements or expressions. Handler bodies do not count
by themselves. Rust returns zero for this syntax, including code using
`Result` or `?`.

A continuation has a token from an expression started on an earlier
line. A call split as `f(`, `x`, `)` contributes two continuation lines.
Blocks and parameter lists reset the enclosing expression. Wrapping a
signature alone, comments and multiline literal contents do not count.
The measure depends on the grammar and formatting conventions.

Nesting uses the first code token of each function line. The signature
and top-level body start at zero. Nested blocks and single control
bodies add one level. Braces align with their block header. Blank lines,
comments and indentation width have no weight. Lines with several
statements count once. Nested named functions start their own depth
and own their tokens. Snapshot depth pools lines across functions,
so longer functions contribute more samples.

The body starts at the Python colon, C++ initializer list or opening
block. CC counts short-circuit operators, conditional expressions,
handlers and comprehension clauses. Unconditional loops add no decision.
Rust counts non-wildcard match arms, guards, let-else and propagation
with `?`. The analysis runs before macro expansion. Lambda and closure
text contributes to body size but their decisions are excluded.

## Local state

The CFG models branches, loops, break, continue and early exits.
Liveness solves the following equations to a fixed point on reachable
nodes, with direct local bindings only. Parameters are excluded.

```text
live_out[s] = union(live_in[t] for t in normal_successors[s])
handler[s]  = live_in[exception[s]] if present, otherwise ∅
live_in[s]  = uses[s] ∪ (live_out[s] − definitions[s]) ∪ handler[s]
```

Usage spans pool locals with at least one reachable read. Reads on one
line contribute zero. Assignments alone do not count. Distances are
lexical, including across alternative branches. The snapshot weights
each eligible local equally. Liveness weights each reachable node equally.

Unsupported control flow can leave both measures unavailable. Examples
include nested case labels, complex Python patterns, exception groups
and some Rust propagation expressions. Aliases, destructors, indirect
reads and interprocedural effects are outside the model.

## Potential defects

- `dead_stores` counts reachable local definitions absent from live_out.
  An initializer may still have side effects.
- `unreachable_statements` counts unreachable source statement entries.
  A declaration lowered to several CFG nodes counts once. The analysis
  does not evaluate constant conditions.
- `unreachable_functions` is an optional snapshot estimate. Supply every
  entry point with repeated `--entry NAME` flags, using names from the
  function report. Missing names are errors. With no roots the result
  is null, including in checkpoint mode.

```sh
./target/release/lens --summary --entry countdown tests/fixtures/mixed
```

The last check follows identifiers referenced in function bodies across
the snapshot. It includes callback references and follows every function
with the same short name. Name collisions or references in dead branches
can hide unused functions. Indirect calls, external users, aliases,
decorators and dynamic dispatch can make used functions look unreachable.
Review findings before removing code.

The former `complexity_debt` used 1,000 SLOC as its unit. Divide historical
values by 1,000 to compare them with `excess_cc_per_sloc`. The nesting
definition also differs from the Python prototype's block baseline.
