use lens::ir::{File, NodeKind};
use lens::metrics::{dead_stores, liveness};
use lens::{Analyzer, Language::*};

#[test]
fn three_frontends_resolve_the_same_local_and_exclude_parameters() {
    for (lang, source) in [
        (Python, "def f(x):\n    y = x\n    return y"),
        (Cpp, "int f(int x) { int y = x; return y; }"),
        (Rust, "fn f(x: i32) -> i32 { let y = x; return y; }"),
    ] {
        let file = Analyzer::default().analyze("f", lang, source).unwrap();
        let cfg = file.functions[0].cfg.as_ref().unwrap();
        assert_eq!(cfg.locals, ["y"]);
        let assign = &cfg.nodes[cfg.entry.unwrap()];
        assert!(assign.uses.is_empty());
        assert_eq!(&*assign.defs, &[0]);
        let exit = &cfg.nodes[assign.successors[0].unwrap()];
        assert_eq!(exit.kind, NodeKind::Exit);
        assert!(source[exit.span.clone()].starts_with("return y"));
        assert_eq!(&*exit.uses, &[0]);
    }
}

#[test]
fn serialized_ir_keeps_edges_and_can_be_measured_without_source() {
    let source = "def f(flag):\n    x = 1\n    if flag: return x\n    return 0";
    let file = Analyzer::default().analyze("f.py", Python, source).unwrap();
    let raw = serde_json::to_value(file).unwrap();
    let function = &raw["functions"][0];
    assert!(function.get("state").is_none());
    let restored: File = serde_json::from_value(raw).unwrap();
    let f = &restored.functions[0];
    let cfg = f.cfg.as_ref().unwrap();
    let test = cfg
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Branch)
        .unwrap();
    assert_eq!(&source[test.span.clone()], "flag");
    assert!(test.successors.iter().all(Option::is_some));
    assert_ne!(test.successors[0], test.successors[1]);
    assert_eq!(dead_stores(&liveness(f).unwrap()), 0);
}

#[test]
fn an_empty_body_has_a_graph_but_no_entry() {
    let file = Analyzer::default()
        .analyze("f.rs", Rust, "fn f() {}")
        .unwrap();
    let f = &file.functions[0];
    let cfg = f.cfg.as_ref().unwrap();
    assert_eq!(cfg.entry, None);
    assert!(cfg.nodes.is_empty());
    assert_eq!(liveness(f).unwrap().statements, 0);
}

#[test]
fn mean_var_usage_span_is_lexical_and_skips_blank_lines_and_comments() {
    for (lang, source) in [
        (
            Python,
            "def f():
    a=1
    consume(a)

    # skip
    b=2
    return a+b",
        ),
        (
            Cpp,
            "int f(){
 int a=1;
 consume(a);
 // skip
 int b=2;
 return a+b;
}",
        ),
        (
            Rust,
            "fn f()->i32{
 let a=1;
 consume(a);

 let b=2;
 return a+b;
}",
        ),
    ] {
        let file = Analyzer::default().analyze("f", lang, source).unwrap();
        let summary = lens::summarize(&[file]);
        assert_eq!(summary.mean_var_usage_span, Some(1.0));
    }
}

#[test]
fn mean_var_usage_span_counts_each_local_once_and_pools_by_local() {
    let source = "def f():
    x = 1
    consume(x)
    consume(x)
    return x

def g():
    a = 1
    b = 2
    prepare()
    return a + b";
    let file = Analyzer::default().analyze("f", Python, source).unwrap();
    let summary = lens::summarize(&[file]);
    assert_eq!(summary.mean_var_usage_span, Some(2.0 / 3.0));
}

#[test]
fn same_line_reads_differ_from_missing_reads() {
    for (source, expected) in [
        ("int f(){ int x=1; return x; }", Some(0.0)),
        ("int f(){ int x=1; return 0; }", None),
    ] {
        let file = Analyzer::default().analyze("f", Cpp, source).unwrap();
        assert_eq!(lens::summarize(&[file]).mean_var_usage_span, expected);
    }
}

#[test]
fn defects_distinguish_unreachable_code_and_unused_values() {
    let source = "def f():
    x = 1
    return 0
    consume(x)
    y = 2";
    let file = Analyzer::default().analyze("f", Python, source).unwrap();
    let files = [file];
    let report = lens::report::Report::new(&files);
    let json = serde_json::to_value(report).unwrap();
    let summary = &json["summary"];
    let function = &json["files"][0]["functions"][0];
    assert_eq!(summary["defects"]["dead_stores"], 1);
    assert_eq!(summary["defects"]["unreachable_statements"], 2);
    assert_eq!(function["defects"]["dead_stores"], 1);
    assert_eq!(function["defects"]["unreachable_statements"], 2);
    assert!(summary["defects"]["unreachable_functions"].is_null());
    assert!(summary["mean_var_usage_span"].is_null());
    assert!(summary.get("dead_stores").is_none());
    assert!(function.get("state").is_none());
    assert!(summary.get("complex_function_share").is_none());
    assert!(summary.get("erosion").is_none());
}

#[test]
fn mean_var_usage_span_uses_actual_read_lines_and_ignores_writes() {
    let source = "def f():
    x = 1
    prepare()
    consume(
        x, x,
        123,
        x)
    x = 2
    return 0
    consume(x)";
    let file = Analyzer::default().analyze("f", Python, source).unwrap();
    let files = [file];
    let report = lens::report::Report::new(&files);
    assert_eq!(report.summary.mean_var_usage_span, Some(2.0));
    let json = serde_json::to_value(report).unwrap();
    assert_eq!(json["files"][0]["functions"][0]["mean_var_usage_span"], 2.0);
}

#[test]
fn split_declarations_and_try_bindings_count_once() {
    for (lang, source) in [
        (Cpp, "void f(){return; int x=1,y=2;}"),
        (Rust, "fn f(){return; let x = compute()?;}"),
        (
            Python,
            "def f():\n    return\n    for i in xs:\n        run(i)",
        ),
    ] {
        let file = Analyzer::default().analyze("f", lang, source).unwrap();
        let defects = lens::summarize(&[file]).defects;
        let expected = if lang == Python { 2 } else { 1 };
        assert_eq!(defects.unreachable_statements, Some(expected));
    }
}

#[test]
fn explicit_roots_follow_cross_file_references_and_cycles() {
    use lens::metrics::defects::unreachable_functions;
    let mut a = Analyzer::default();
    let files = [
        a.analyze("a.py", Python, "def main(): run(callback)")
            .unwrap(),
        a.analyze(
            "b.py",
            Python,
            "def run(f): f()
def callback(): pass
def left(): right()
def right(): left()",
        )
        .unwrap(),
    ];
    let count = |entries: &[String]| unreachable_functions(&files, entries);
    assert_eq!(count(&[]), Ok(None));
    assert!(count(&["typo".into()]).is_err());
    assert_eq!(count(&["main".into()]), Ok(Some(2)));
    assert_eq!(count(&["main".into(), "left".into()]), Ok(Some(0)));
}
