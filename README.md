# Lens

Lens measures Python and C++ source files and directories. Run from the
repository root. Each invocation writes one YAML report.

| Command | Scope |
| --- | --- |
| `uv run lens PATH` | Snapshot totals and individual named functions with file and source range |
| `uv run lens --normalized-style PATH` | Pooled function metrics and sample sizes |
| `uv run lens --snapshot-style PATH` | Whole-file style, including top-level code, comments and docstrings |

## Function size and local state

These measurements are available in all three modes. The default report also
includes individual function values. An empty denominator produces YAML null.

- `body_chars` is `code_chars - signature_chars`. It includes Python's header
  colon, C++ braces and constructor initializers. `mean_function_body_chars`
  gives each named function equal weight.
- `live_variable_pressure` counts locals after each function code line from
  declaration through the line preceding the last lexical read. The snapshot
  mean weights each function code line equally.
- `branch_state_pressure` counts locals declared before an if or loop header
  and read after its line. Each if or loop node has equal weight. Functions
  without these sites contribute no observations.

Both pressure metrics use the same local bindings as `mean_use_distance`.
They approximate lifetimes in source order. They do not model execution paths,
overwrites or loop back edges. A local read only on its declaration line adds
zero pressure. A branch with no spanning locals contributes zero.

## Other measurements

- `loc` counts physical lines. `sloc` counts lines with code outside comments
  and docstrings. Python function SLOC excludes nested function definitions.
  The reported source range still spans the entire function.
- `cc` estimates cyclomatic complexity from syntax. It starts at 1 per named
  function and adds one per recognized decision, such as a conditional, loop
  condition, exception handler, short-circuit operator, comprehension clause,
  or non-wildcard match case. Nested named functions get their own branch
  counts. Lambda bodies are excluded.
- `erosion` is the share of `cc * sqrt(sloc)` belonging to functions with
  `cc > 10`. It is null when there are no functions.
- `loops` and `loop_depth` count loops and their maximum lexical nesting in
  each function. Each Python comprehension's `for` clause counts as a loop.
- `expression_wrap_score` counts distinct source lines with expression
  tokens after the expression's opening line. A closing delimiter can count.
  Blank lines, comments, multiline literal contents, and lines added only to
  wrap a signature do not count.
- `indent_density` is the mean structural depth per function SLOC. Each
  enclosing statement suite adds one level, including an unbraced C++ control
  body. An expression continuation adds no level.
- `mean_use_distance` measures the distance in SLOC from a local declaration
  (the first binding in Python) to each direct read. The mean gives each local
  with reads equal weight. Parameters, fields, globals, and locals inside
  nested callables are excluded from the enclosing function's score. The
  analysis is lexical and does not resolve aliases or track reaching writes.
  C++ declarations that the grammar treats as function prototypes do not
  contribute, even when type information would identify a local variable.
- `median_use_distance` and `p90_use_distance` summarize the same per-binding
  averages. `use_distance_bindings` counts their observations. The percentiles
  use linear interpolation across the observed range.
- `structural_clone_sloc` counts lines in repeated, non-overlapping statement
  trees within a file. `structural_clone_fraction` divides by file or snapshot
  SLOC. Each occurrence spans at least three code lines and has a fingerprint
  of at least 24 tokens and block markers. The fingerprint normalizes consistent
  identifier renaming and preserves operators, literals, and direct call names.
  The metric detects syntactic clones within the supported statements and
  blocks.
- `exceptions_sloc` counts distinct code lines in `try`, `except`, `except*`,
  `catch`, and `finally` headers and in `raise` or `throw` constructs. The
  normal body and handler body contribute only where they contain one of
  those constructs. `exceptions_verbosity` divides by SLOC and is null when
  there are no code lines.
- `code_chars` counts source characters in a named function, including its
  signature. Whitespace, comments, Python docstrings, and nested function
  definitions are excluded. Characters in literals count under the same
  whitespace rule. `mean_function_code_chars` averages these counts over the
  snapshot's functions and is null when there are none.
- `signature_chars` counts characters in the declaration header of a named
  function under the same whitespace and comment rules. It includes return
  types, names, parameters, defaults and qualifiers when present. Prefixes
  outside the definition node, such as Python decorators and C++ template
  declarations, are excluded, as are the constructor initializer list and
  Python's terminal colon. `mean_signature_chars` averages across functions.

## Implementation

`src/lens/metrics/` owns individual measurements. `src/lens/report.py` assembles
the detailed report and `src/lens/snapshot.py` assembles whole-file style.
`src/lens/metrics/normalized.py` pools function measurements. The CLI
and corpus experiments share these implementations. Style measurements
reuse the syntax tree produced during parsing.

`src/lens/read_src.py` reads files and selects a `Parser` by extension.
Each parser takes a relative path and source bytes and returns the IR in
`repr.py`. Use `function.body.walk()` to inspect branches, loops, exception
handlers, local bindings or declarations, and calls. Each node has a one-based
line and UTF-8 byte column. Block nodes use `role` for context such as
`body`, `condition`, or `else`. `function.parameters` holds the named parameters.
Call nodes retain the callee expression as written in the source. The IR
models source structure, with no control-flow edges or name resolution.
The library's `metrics/` modules work on the IR. The CLI registers parsers
and assembles the YAML report.

## Tests

Run the Lens suite from the repository root:

```sh
uv run --locked pytest tests
```
