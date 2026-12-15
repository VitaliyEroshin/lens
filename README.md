# Lens

Lens is a Rust library and CLI that measures complexity, nesting and local
variable usage in Python, C++ and Rust. It writes JSON to stdout.

## Quick start

From the repository root with stable Rust installed, run

```sh
cargo build --release --locked
./target/release/lens --summary tests/fixtures/mixed
```

Replace `tests/fixtures/mixed` with a file or directory. Omit `--summary`
to include individual files and functions with source line numbers.

| Option | Use |
| --- | --- |
| `--python-only` | Analyze only Python files. |
| `--cache-dir DIR` | Reuse parsed files across runs. |
| `--entry NAME` | Estimate unreachable functions. Repeat for each entry point. |
| `--checkpoints FILE...` | Analyze successive versions of one file in order. Emits one JSON report per line. Use this option alone. |

## Metrics

SLOC counts code lines, excluding comments and Python docstrings.
Cyclomatic complexity (CC) starts at one and increases with each decision.

| Summary field | Meaning |
| --- | --- |
| `mean_body_chars` | Average function body size without whitespace or comments |
| `mean_nesting_depth` | Average block depth across function code lines |
| `linear_function_ratio` | Fraction of functions with CC = 1 |
| `decisions_per_sloc` | Decisions divided by total function SLOC |
| `excess_cc_per_sloc` | Sum of max(CC − 10, 0) divided by total file SLOC |
| `mean_live_vars` | Average live locals after each reachable control-flow node |
| `mean_var_usage_span` | Average SLOC distance between a local’s first and last reachable read |
| `exceptions_verbosity` | Fraction of code lines containing exception syntax |
| `expression_wrap_rate` | Fraction of code lines that continue an expression |

Local metrics exclude parameters. Compare `state_functions` with `functions`
to check control-flow coverage. Unavailable metrics are `null`.

The `defects` section flags dead stores, unreachable statements and, with
`--entry`, potentially unreachable functions. Review findings before deleting
code. Function reachability relies on name matching and can miss dynamic calls.

[Library API](src/lib.rs) · [Metrics](src/metrics.rs) · [Report types](src/report.rs)
