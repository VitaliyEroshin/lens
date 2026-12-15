use lens::{Analyzer, Language, Language::*, metrics::*, summarize};

fn parse(lang: Language, source: &str) -> lens::File {
    Analyzer::default()
        .analyze("example", lang, source)
        .unwrap()
}

#[test]
fn nested_bodies_add_one_per_level_regardless_of_indentation() {
    let py = "def f(x):
    if x:
        # comment

        while x:
            run()
    done()";
    for (lang, source, lines) in [
        (Python, py, 5),
        (
            Cpp,
            "void f(){\nif(x){\nwhile(x){\nrun();\n}\n}\ndone();\n}",
            8,
        ),
        (
            Rust,
            "fn f(){\nif x {\nwhile x {\nrun();\n}\n}\ndone();\n}",
            8,
        ),
    ] {
        let f = &parse(lang, source).functions[0];
        assert_eq!(f.sloc, lines);
        // The inner closing brace is at the depth of its loop header.
        let sum = if lang == Python { 3.0 } else { 4.0 };
        assert_eq!(mean_nesting_depth(f), Some(sum / lines as f64));
    }
}

#[test]
fn unbraced_branches_and_else_if_keep_sibling_depths() {
    let file = parse(
        Cpp,
        "void f(){
        if(a)
            run();
        else if(b)
            next();
        else
            last();
    }",
    );
    assert_eq!(file.functions[0].nesting_sum, 3);
}

#[test]
fn multiple_tokens_per_line_count_once_and_nested_owners_reset() {
    let file = parse(
        Python,
        "def f(x):
    if x:
        def g():
            return 3
        a = g() + g()
        return a
    return 0",
    );
    assert_eq!(file.functions[0].nesting_sum, 2);
    assert_eq!(file.functions[1].nesting_sum, 0);
    assert_eq!(summarize(&[file]).mean_nesting_depth, Some(2.0 / 7.0));
}

#[test]
fn nesting_survives_unsupported_cfg_and_empty_snapshots() {
    let file = parse(
        Python,
        "def f():\n    try:\n        go()\n    except* Error:\n        stop()",
    );
    assert!(file.functions[0].cfg.is_none());
    assert_eq!(summarize(&[file]).mean_nesting_depth, Some(0.4));
    assert_eq!(summarize(&[]).mean_nesting_depth, None);
}
