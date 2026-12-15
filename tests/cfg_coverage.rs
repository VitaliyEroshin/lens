use lens::metrics::{dead_stores, liveness, mean_var_usage_span};
use lens::{Analyzer, Function, Language, Language::*};

fn parse(lang: Language, source: &str) -> Function {
    Analyzer::default()
        .analyze("sample", lang, source)
        .unwrap()
        .functions
        .remove(0)
}

fn stores(f: &Function) -> usize {
    dead_stores(&liveness(f).unwrap())
}

#[test]
fn separate_for_loops_keep_distinct_bindings() {
    let f = parse(
        Cpp,
        "void f(){
        for(int i=0;i<5;++i) consume(i);
        for(int i=0;i<7;++i) consume(i);
    }",
    );
    let g = f.cfg.as_ref().unwrap();
    assert_eq!(g.locals, ["i", "i"]);
    assert_eq!(mean_var_usage_span(&f), Some(0.0));
    assert_eq!(stores(&f), 0);
}

#[test]
fn cpp_shadowing_does_not_hide_earlier_or_later_reads() {
    let f = parse(
        Cpp,
        "int f(){
        int x=1;
        { use(x); int x=2; x=3; use(x); }
        return x;
    }",
    );
    assert_eq!(stores(&f), 1);
    assert_eq!(mean_var_usage_span(&f), Some(0.5));
}

#[test]
fn range_expression_sees_outer_name() {
    let f = parse(Cpp, "void f(){auto x=get(); for(auto x : x) consume(x);}");
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals, ["x", "x"]);
}

#[test]
fn cpp_condition_variables_end_at_branch_boundary() {
    let f = parse(
        Cpp,
        "int f(){
        int x=1;
        if(auto x=get(); x) use(x);
        if(auto x=get()) use(x);
        while(auto x=get()) use(x);
        return x;
    }",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals.len(), 4);
}

#[test]
fn comprehension_reads_outer_iterable_but_not_shadowed_locals() {
    let f = parse(
        Python,
        "def f():
    x = rows()
    y = unused()
    limit = 3
    return {y:x for x in x for y in x if y > limit}",
    );
    assert_eq!(f.cfg.as_ref().unwrap().locals, ["limit", "x", "y"]);
    assert_eq!(stores(&f), 1);
}

#[test]
fn nested_comprehension_captures_only_free_names() {
    let f = parse(
        Python,
        "def f(rows):
    x=1
    offset=2
    return [[x + offset for x in row] for row in rows]",
    );
    assert_eq!(stores(&f), 1);
}

#[test]
fn lazy_expressions_evaluate_the_first_iterable_and_defaults_now() {
    let f = parse(
        Python,
        "def f():
    xs = items()
    y = 2
    g = (x for x in xs)
    return map(lambda x, n=y: x+n, g)",
    );
    assert_eq!(stores(&f), 0);
    let captured = parse(Python, "def f():\n    x=1\n    return lambda: x");
    assert_eq!(stores(&captured), 0);
    assert!(captured.cfg.unwrap().locals.is_empty());
}

#[test]
fn captureless_cpp_lambda_does_not_leak_parameter_reads() {
    let f = parse(Cpp, "void f(){ int x=1; run([](int x){return x;}); }");
    assert_eq!(stores(&f), 1);
}

#[test]
fn exception_reads_value_before_failed_assignment() {
    for (lang, source) in [
        (
            Python,
            "def f():
    x = 1
    try:
        x = risky()
    except ValueError:
        return x
    return 0",
        ),
        (
            Cpp,
            "int f(){
            int x=1;
            try { x=risky(); } catch (...) { return x; }
            return 0;
        }",
        ),
    ] {
        let f = parse(lang, source);
        assert_eq!(stores(&f), 1);
        assert_eq!(liveness(&f).unwrap().unreachable_statements, 0);
        let g = f.cfg.unwrap();
        let init = g.entry.unwrap();
        let assign = g.nodes[init].successors[0].unwrap();
        assert!(g.nodes[assign].exception.is_some());
        assert!(g.nodes[init].exception.is_none());
    }
}

#[test]
fn exception_alias_and_normal_else_are_separate() {
    let f = parse(
        Python,
        "def f():
    try:
        x=read()
    except ValueError as exc:
        return str(exc)
    else:
        return x
    never()",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 1);
}

#[test]
fn unsupported_constructs_explain_why() {
    for (lang, src, why) in [
        (
            Python,
            "def f():\n match v:\n  case T(x): use(x)",
            "complex_pattern",
        ),
        (Cpp, "void f(){goto missing;}", "unknown_label"),
    ] {
        let f = parse(lang, src);
        assert!(f.cfg.is_none());
        assert_eq!(f.cfg_error.as_deref(), Some(why));
    }
}

#[test]
fn cpp_direct_init_requires_value_evidence() {
    let f = parse(Cpp, "void f(int n){ T x(n); T y(x); use(y); }");
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals, ["x", "y"]);
    let prototype = parse(Cpp, "void f(){ T x(Unknown); }");
    assert_eq!(stores(&prototype), 0);
    assert!(prototype.cfg.as_ref().unwrap().locals.is_empty());
    assert_eq!(prototype.cfg.unwrap().notes, ["ambiguous_declarator"]);
}

#[test]
fn array_bounds_and_do_while_are_evaluated() {
    let f = parse(
        Cpp,
        "int f(){
        const int n=4;
        int a[n];
        int x=0;
        do { x=1; } while(check(a));
        return x;
    }",
    );
    assert_eq!(stores(&f), 1);
}

#[test]
fn loop_break_skips_else() {
    let f = parse(
        Python,
        "def f(xs):
    x=1
    for v in xs:
        use(v)
        break
    else:
        x=2
    return x",
    );
    assert_eq!(stores(&f), 0);
}

#[test]
fn cpp_catch_binding_is_local_to_handler() {
    let f = parse(
        Cpp,
        "int f(){
        int e=3;
        try { run(); } catch(const Error& e){ log(e); }
        return e;
    }",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals, ["e", "e"]);
}

#[test]
fn switch_falls_through_but_break_skips_default() {
    let f = parse(
        Cpp,
        "int f(int k){
        int x=0;
        switch(k){
            case 1: x=1;
            case 2: use(x); break;
            default: return 0;
        }
        return x;
    }",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 0);
}

#[test]
fn goto_bypasses_a_store_and_rejoins_the_label() {
    let f = parse(Cpp, "int f(){ int x=0; goto end; x=1; end: return x; }");
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 1);
}

#[test]
fn both_build_configurations_can_supply_a_value() {
    let f = parse(
        Cpp,
        "int f(){
        int x=0;
        #ifdef A
        x=1;
        #else
        x=2;
        #endif
        return x;
    }",
    );
    assert_eq!(stores(&f), 1);
    assert_eq!(f.cfg.unwrap().notes, ["conditional_compilation"]);
}

#[test]
fn finally_resumes_return_without_falling_through() {
    let f = parse(
        Python,
        "def f():
    x = 1
    try:
        return
    finally:
        use(x)
    skipped()",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 1);
}

#[test]
fn cleanup_stores_are_counted_once_across_transfers() {
    let f = parse(
        Python,
        "def f(stop):
    try:
        if stop: return
        work()
    finally:
        x = 1
        y = 2
    use(x)",
    );
    let flow = liveness(&f).unwrap();
    assert_eq!(flow.definitions, 2);
    assert_eq!(flow.unreachable_statements, 0);
    assert_eq!(stores(&f), 1);
}

#[test]
fn context_manager_can_suppress_an_exception() {
    let f = parse(
        Python,
        "def f():
    x = source()
    with open(x) as stream:
        raise Error(stream)
    use(x)",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 0);
    assert_eq!(f.cfg.unwrap().locals, ["stream", "x"]);
}

#[test]
fn match_binds_before_guard_and_capture_has_no_miss() {
    let f = parse(
        Python,
        "def f(v):
    match v:
        case [x] if x: return 0
        case other: return other
    skipped()",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 1);
    assert_eq!(f.cfg.unwrap().locals, ["other", "x"]);
}

#[test]
fn break_through_finally_skips_loop_else() {
    let f = parse(
        Python,
        "def f():
    x = 1
    while running():
        try:
            break
        finally:
            use(x)
        skipped()
    else:
        return
    done()",
    );
    assert_eq!(liveness(&f).unwrap().unreachable_statements, 1);
    assert_eq!(stores(&f), 0);
}

#[test]
fn value_capture_reads_the_current_value_only() {
    let f = parse(Cpp, "void f(){ int x=1; run([x]{use(x);}); x=2; }");
    assert_eq!(stores(&f), 1);
    assert_eq!(f.cfg.unwrap().locals, ["x"]);
}

#[test]
fn generator_reads_local_but_global_and_annotation_are_not_stores() {
    let f = parse(
        Python,
        "def f():
    global total
    total = 3
    x: int
    x = 1
    yield x",
    );
    assert_eq!(liveness(&f).unwrap().definitions, 1);
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals, ["x"]);
}

#[test]
fn alternative_declarations_feed_the_same_read_after_endif() {
    let f = parse(
        Cpp,
        "int f(){
        #ifdef A
        int x=1;
        { int x=3; use(x); }
        #else
        int x=2;
        #endif
        return x;
    }",
    );
    assert_eq!(stores(&f), 0);
}

#[test]
fn conditional_declarations_in_nested_blocks_stay_distinct() {
    let f = parse(
        Cpp,
        "int f(){
        int x=0;
        #ifdef A
        { int x=1; use(x); }
        #else
        { int x=2; use(x); }
        #endif
        return x;
    }",
    );
    assert_eq!(stores(&f), 0);
    assert_eq!(f.cfg.unwrap().locals, ["x", "x", "x"]);
}
