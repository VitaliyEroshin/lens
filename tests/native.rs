use lens::{
    Analyzer,
    Language::{Cpp, Python},
    metrics::*,
    summarize,
};
use std::process::Command;

fn python(source: &str) -> Liveness {
    let file = Analyzer::default().analyze("f.py", Python, source).unwrap();
    liveness(&file.functions[0]).unwrap()
}

#[test]
fn formatting_does_not_change_liveness() {
    let a =
        python("def f(x):\n    y = x + 1\n    if y: return y\n    return 0");
    let b = python(
        "def f(x):
    y = x + 1
    # condition
    if (
        y
    ):
        return y
    return 0",
    );
    assert_eq!(a.statements, 4);
    assert_eq!(mean_live_vars(&a), Some(0.5));
    assert_eq!(a, b);
}

#[test]
fn overwrites_kill_old_values_in_both_languages() {
    let mut analyzer = Analyzer::default();
    for (lang, code) in [
        (
            Python,
            "def f(x):\n    a=x+1\n    if x: use(x)\n    a=0\n    return a",
        ),
        (
            Cpp,
            "int f(int x) { int a=x+1; if(x) use(x); a=0; return a; }",
        ),
    ] {
        let file = analyzer.analyze("f", lang, code).unwrap();
        let state = liveness(&file.functions[0]).unwrap();
        assert_eq!(dead_stores(&state), 1);
        assert_eq!(mean_live_vars(&state), Some(0.2));
    }
}

#[test]
fn joins_consider_all_alternatives_and_early_returns() {
    let state = python(
        "def f(x):
    a=1
    if x: a=2
    elif x is None: return 0
    else: a=3
    return a
    b=7",
    );
    assert_eq!(state.branches, 2);
    assert_eq!(state.statements, 7);
    assert_eq!(dead_stores(&state), 1);
    let state = python("def f(x):\n    a=1\n    if x: a=2\n    return a");
    assert_eq!(dead_stores(&state), 0);
}

#[test]
fn loop_back_edge_keeps_a_value_live_until_the_next_iteration() {
    let state = python(
        "def f(n):
    a=0
    while n:
        use(a)
        a=n
        n-=1
    return 0",
    );
    assert_eq!(dead_stores(&state), 0);
    let state = python(
        "def f(n):
    while n:
        a=1
        break
        use(a)
    return 0",
    );
    assert_eq!(dead_stores(&state), 1);
    assert_eq!(state.statements, 4);
}

#[test]
fn nested_functions_keep_owners_and_exclude_escaped_locals() {
    let mut analyzer = Analyzer::default();
    let file = analyzer
        .analyze(
            "a.py",
            Python,
            "class A:
    def run(self):
        x=1
        def inner():
            if x: return 2
            return 0
        return inner()
",
        )
        .unwrap();
    assert_eq!(file.functions[0].sloc, 3);
    assert_eq!(cc(&file.functions[0]), 1);
    let cfg = file.functions[0].cfg.as_ref().unwrap();
    assert!(cfg.notes.iter().any(|n| n == "escaped_local"));
    assert!(!cfg.locals.iter().any(|n| n == "x"));
    assert_eq!(file.functions[1].name, "A.run.inner");
    assert_eq!(cc(&file.functions[1]), 2);
    let cpp = analyzer
        .analyze(
            "a.cpp",
            Cpp,
            "int f(){ int x=1; auto g=[&]{return x;}; return g(); }",
        )
        .unwrap();
    let cfg = cpp.functions[0].cfg.as_ref().unwrap();
    assert!(cfg.notes.iter().any(|n| n == "escaped_local"));
    assert!(!cfg.locals.iter().any(|n| n == "x"));
    let summary = summarize(&[cpp]);
    assert_eq!(summary.state_functions, 1);
    assert!(summary.mean_live_vars.is_some());
    assert_eq!(summary.defects.dead_stores, Some(0));
}

#[test]
fn comments_docstrings_and_unicode_are_counted_by_token() {
    let file = Analyzer::default()
        .analyze(
            "a.py",
            Python,
            concat!(
                "\u{feff}# hello\r\ndef f(x):\r\n",
                "    \"doc\"\r\n    return 'é' # ignored\r\n"
            ),
        )
        .unwrap();
    assert_eq!((file.loc, file.sloc), (4, 2));
    let f = &file.functions[0];
    assert_eq!(f.body_chars, 10);
}

#[test]
fn grammar_fixtures_cover_loops_exceptions_and_namespaces() {
    let mut a = Analyzer::default();
    let py = a
        .analyze("rows.py", Python, include_str!("fixtures/python/rows.py"))
        .unwrap();
    let f = &py.functions[0];
    assert_eq!((cc(f), f.loops), (8, 4));
    let cpp = a
        .analyze("records.cpp", Cpp, include_str!("fixtures/cpp/records.cpp"))
        .unwrap();
    let f = &cpp.functions[0];
    assert_eq!((cc(f), f.loops), (4, 2));
    let cpp = a
        .analyze("record.cpp", Cpp, include_str!("fixtures/cpp/record.cpp"))
        .unwrap();
    assert_eq!(cpp.functions[0].name, "project::Record::Nested::run");
    assert_eq!(cpp.functions[1].name, "project::Record::restore");
}

#[test]
fn invalid_sources_fail_and_empty_snapshots_have_no_means() {
    let mut a = Analyzer::default();
    for src in ["def (", "def f(x):\n    if x:\n    return 1"] {
        assert!(a.analyze("bad.py", Python, src).is_err());
    }
    assert!(a.analyze("bad.cpp", Cpp, "int f( {").is_err());
    let summary = summarize(&[]);
    assert_eq!(summary.excess_cc_per_sloc, None);
    assert_eq!(summary.mean_body_chars, None);
}

#[test]
fn binary_emits_a_deterministic_pooled_snapshot() {
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_lens"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let report = run(&["tests/fixtures/mixed"]);
    let summary = run(&["--summary", "tests/fixtures/mixed"]);
    let py = run(&["--python-only", "tests/fixtures/mixed"]);
    assert_eq!(py["files"].as_array().unwrap().len(), 1);
    assert_eq!(py["files"][0], report["files"][0]);
    assert_eq!(py["summary"]["sloc"], 6);
    assert_eq!(report["summary"], summary);
    assert_eq!(report["files"][0]["path"], "countdown.py");
    assert_eq!(summary["sloc"], 7);
    assert_eq!(summary["mean_body_chars"], 30.5);
    assert_eq!(summary["mean_live_vars"], 4.0 / 6.0);
}

#[test]
fn empty_range_preserves_the_previous_binding() {
    let state = python(
        "def f(xs):\n    x=42\n    for x in xs:\n        use(x)\n    return x",
    );
    assert_eq!(dead_stores(&state), 0);
}

#[test]
fn cpp_declarators_are_evaluated_in_order() {
    let file = Analyzer::default()
        .analyze("f.cpp", Cpp, "int f(){int x=1, y=x; return y;}")
        .unwrap();
    let state = liveness(&file.functions[0]).unwrap();
    assert_eq!(dead_stores(&state), 0);
    assert_eq!(mean_live_vars(&state), Some(2.0 / 3.0));
}

#[test]
fn field_and_keyword_labels_do_not_read_locals() {
    let state = python(
        "def f(obj):
    value = 1
    key = 2
    x = 3
    return obj.value(key=x)",
    );
    assert_eq!(dead_stores(&state), 2);
    assert_eq!(mean_live_vars(&state), Some(0.25));
}

#[test]
fn worker_count_preserves_full_report_order() {
    let run = |threads: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_lens"))
            .env("RAYON_NUM_THREADS", threads)
            .arg("tests/fixtures")
            .output()
            .unwrap();
        assert!(output.status.success());
        output.stdout
    };
    assert_eq!(run("1"), run("4"));
}

#[test]
fn live_sets_span_multiple_machine_words() {
    let mut source = String::from("def f(flag):\n");
    for i in 0..130 {
        source.push_str(&format!("    x{i} = {i}\n"));
    }
    source.push_str("    if flag: return 0\n    return (");
    for i in 0..129 {
        source.push_str(&format!("x{i},"));
    }
    source.push(')');
    let state = python(&source);
    assert!(state.live_out >= 129);
    assert_eq!(dead_stores(&state), 1);
}

#[test]
fn cache_reuses_renames_and_recovers_from_damage_and_same_length_edits() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("cache");
    let a = temp.path().join("a.py");
    let b = temp.path().join("b.py");
    std::fs::write(&a, "def f(x):\n    a=x\n    if x: return a\n    return 0")
        .unwrap();
    let run = |path: &std::path::Path, cached: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lens"));
        if cached {
            cmd.arg("--cache-dir").arg(&cache);
        }
        let result = cmd.arg(path).output().unwrap();
        assert!(result.status.success());
        result.stdout
    };
    let original = run(&a, false);
    assert_eq!(run(&a, true), original);
    assert_eq!(run(&a, true), original);
    std::fs::rename(&a, &b).unwrap();
    assert_eq!(run(&b, true), run(&b, false));
    let entries = || {
        std::fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>()
    };
    assert_eq!(entries().len(), 1);
    std::fs::write(&entries()[0], b"bad entry").unwrap();
    assert_eq!(run(&b, true), run(&b, false));
    assert!(entries()[0].metadata().unwrap().len() > 32);
    let before = run(&b, true);
    std::fs::write(&b, "def f(x):\n    a=x\n    if x: return x\n    return 0")
        .unwrap();
    assert_ne!(before, run(&b, true));
    assert_eq!(run(&b, true), run(&b, false));
}

#[test]
fn incremental_revisions_match_fresh_trees_after_edits_and_errors() {
    let mut revisions = lens::RevisionAnalyzer::default();
    let mut fresh = Analyzer::default();
    for (lang, source) in [
        (Python, "def f():\n    return 'é'\n"),
        (Python, "def f():\n    return 'è'\n"),
        (Python, "def f():\n    return 'ħ'\n"),
        (Python, "def ("),
        (Python, "# 👋\r\ndef f():\r\n    return 'é'\r\n"),
        (Python, ""),
        (Python, "x = 0"),
        (Python, "x = 0"),
        (Cpp, "int f(){return 1;}"),
        (Cpp, "int f(){if (test()) return 1; return 2;}"),
    ] {
        let expected = fresh.analyze("file", lang, source);
        let got = revisions.analyze("file", lang, source);
        assert_eq!(
            serde_json::to_value(got).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
}

#[test]
fn cli_entry_points_are_explicit_and_checked() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lens"))
            .args(args)
            .arg("tests/fixtures/mixed")
            .output()
            .unwrap()
    };
    let single = run(&["--entry", "countdown"]);
    let both = run(&[
        "--summary",
        "--entry",
        "countdown",
        "--entry",
        "milliseconds",
    ]);
    let json = |out: std::process::Output| {
        assert!(out.status.success());
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let summary = &json(single)["summary"];
    assert_eq!(summary["defects"]["unreachable_functions"], 1);
    assert_eq!(json(both)["defects"]["unreachable_functions"], 0);
    assert!(!run(&["--entry", "typo"]).status.success());
}
