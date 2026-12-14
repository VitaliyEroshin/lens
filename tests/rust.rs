use lens::{Analyzer, Language::Rust, RevisionAnalyzer, metrics::*};
use std::process::Command;

fn parse(source: &str) -> lens::File {
    Analyzer::default().analyze("lib.rs", Rust, source).unwrap()
}

#[test]
fn rust_names_signatures_and_comments() {
    let file = parse(
        r#"mod math {
    trait Value {
        fn required(&self);
        fn value(&self) -> i32 { 0 }
    }
    struct A;
    impl A {
        /// A doc comment
        pub fn double(x: i32) -> i32 {
            /* block
               comment */
            x * 2 // trailing
        }
    }
}"#,
    );
    assert_eq!(file.functions.len(), 2);
    assert_eq!(file.functions[0].name, "math::Value::value");
    let f = &file.functions[1];
    assert_eq!(f.name, "math::A::double");
    assert_eq!((f.start, f.end, f.sloc), (9, 13, 3));
    assert_eq!(f.signature_chars, "pubfndouble(x:i32)->i32".len());
    assert_eq!(f.body_chars, "{x*2}".len());
}

#[test]
fn rust_decisions_and_explicit_exits() {
    let file = parse(
        "fn read(x: Option<i32>) -> Option<i32> {
            let v = x?;
            match v {
                1 if check(v) && ready() => return Some(1),
                2 | 3 => Some(v),
                _ => None,
            }
        }",
    );
    let f = &file.functions[0];
    // Base + propagation + two patterns + guard + short circuit.
    assert_eq!(cc(f), 6);
    assert_eq!((f.exits, f.calls, f.exceptions_sloc), (2, 4, 0));
    assert!(f.cfg.is_none());
}

#[test]
fn rust_loop_and_assignment_flow() {
    let file = parse(
        "fn sum(xs: &[i32]) -> i32 {
            let mut s = 0;
            for x in xs {
                if *x < 0 { continue; }
                s += x;
            }
            s
        }",
    );
    let f = &file.functions[0];
    assert_eq!((cc(f), f.loops, f.loop_depth, f.exits), (3, 1, 1, 1));
    let state = &liveness(f).unwrap();
    assert_eq!(state.branches, 2);
    assert_eq!(dead_stores(state), 0);
    assert_eq!(branch_state_pressure(state), Some(1.5));
    let file = parse("fn f() -> i32 { let mut n = 0; n = 1; n }");
    let flow = &liveness(&file.functions[0]).unwrap();
    assert_eq!(dead_stores(flow), 1);
    assert_eq!(live_variable_pressure(flow), Some(1.0 / 3.0));
}

#[test]
fn rust_unconditional_loop_and_closure_ownership() {
    let file = parse(
        "fn run(mut n: i32) {
            loop {
                while n > 0 { n -= 1; }
                break;
            }
            let check = |x| if x { yes() } else { no() };
        }",
    );
    let f = &file.functions[0];
    assert_eq!((cc(f), f.loops, f.loop_depth, f.calls), (2, 2, 2, 0));
    assert!(f.cfg.is_none());
}

#[test]
fn rust_shadowing_and_macro_expansion_are_not_guessed() {
    for source in [
        "fn f() { let x = 1; let x = x + 1; }",
        "fn f(x: i32) { let x = x + 1; }",
        r#"fn f() { let x = 1; println!("{x}"); }"#,
    ] {
        assert!(parse(source).functions[0].cfg.is_none());
    }
}

#[test]
fn rust_revisions_and_directory_cache() {
    let mut analyzer = RevisionAnalyzer::default();
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir(&src).unwrap();
    for code in ["fn f() {}", "fn f() { g(); }"] {
        let file = analyzer.analyze("lib.rs", Rust, code).unwrap();
        std::fs::write(src.join("lib.rs"), code).unwrap();
        let files = [file];
        let expected = lens::report::Report::new(&files);
        let run = || {
            let output = Command::new(env!("CARGO_BIN_EXE_lens"))
                .arg("--cache-dir")
                .arg(dir.path().join("cache"))
                .arg(&src)
                .output()
                .unwrap();
            assert!(output.status.success());
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
        };
        let report = run();
        assert_eq!(report, serde_json::to_value(expected).unwrap());
        assert_eq!(run(), report);
    }
    assert!(analyzer.analyze("bad.rs", Rust, "fn bad( {").is_err());
}

#[test]
fn rust_propagation_binds_only_on_success() {
    let file = parse(
        "fn f(input: Option<i32>) -> Option<i32> {
            let x = input?;
            check(x)?;
            Some(x)
        }",
    );
    let f = &file.functions[0];
    assert_eq!((cc(f), f.exits, f.exceptions_sloc), (3, 2, 0));
    let state = &liveness(f).unwrap();
    assert_eq!(state.statements, 4);
    assert_eq!(state.branches, 2);
    assert_eq!(branch_state_pressure(state), Some(0.5));
    assert_eq!(dead_stores(state), 0);
}

#[test]
fn guard_on_wildcard_counts_only_the_guard() {
    let file =
        parse("fn f(x: i32) -> i32 { match x { _ if x > 2 => x, _ => 0 } }");
    assert_eq!(cc(&file.functions[0]), 2);
}
