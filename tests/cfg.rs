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
