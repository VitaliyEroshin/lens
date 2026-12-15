use lens::{Analyzer, File, Language, Language::*, summarize};

fn parse(lang: Language, code: &str) -> File {
    Analyzer::default().analyze("example", lang, code).unwrap()
}

#[test]
fn python_wraps_match_the_prototype() {
    let file = parse(
        Python,
        r#"def adjust(
    total, offset
):
    note = """description
    with a second line"""
    return format_value(
        (total
         + offset),
        # Keep the unit explicit.
        note
    )
"#,
    );
    assert_eq!(file.expression_wrap_sloc, 4);
    assert_eq!(file.functions[0].expression_wrap_sloc, 4);
    assert_eq!(summarize(&[file]).expression_wrap_rate, Some(0.4));
}

#[test]
fn cpp_wraps_skip_raw_strings_and_lambda_bodies() {
    let file = parse(
        Cpp,
        r#"int adjust(
    int total, int offset
) {
    auto label = R"(first line
    second line
    )";
    return format_value(
        [] {
            return 1;
        },
        total
        + offset,
        label
    );
}"#,
    );
    assert_eq!(file.expression_wrap_sloc, 6);
}

#[test]
fn rust_counts_call_continuations_but_skips_blocks() {
    let file = parse(
        Rust,
        "fn f(
    x: i32,
) {
    if x > 0 {
        consume(
            x,
        );
    } else {
        other();
    }
}",
    );
    assert_eq!(file.expression_wrap_sloc, 2);
    assert_eq!(file.exceptions_sloc, 0);
}

#[test]
fn exception_headers_and_raises_exclude_handler_bodies() {
    let file = parse(
        Python,
        "def f():
    try:
        work()
    except (
        A, B
    ):
        log()
        raise Error(
            msg
        )
    else:
        done()
    finally:
        cleanup()",
    );
    assert_eq!(file.exceptions_sloc, 8);
    assert_eq!(file.functions[0].exceptions_sloc, 8);
    assert_eq!(file.expression_wrap_sloc, 4);
}

#[test]
fn pooled_rates_use_distinct_rows_and_include_module_code() {
    let files = [
        parse(Cpp, "void f(){ try { throw 1; } catch (...) { throw; } }"),
        parse(Python, "v = (\n 1\n)"),
    ];
    let m = summarize(&files);
    assert_eq!(m.exceptions_verbosity, Some(0.25));
    assert_eq!(m.expression_wrap_rate, Some(0.5));
    assert_eq!(summarize(&[]).exceptions_verbosity, None);
    assert_eq!(summarize(&[]).expression_wrap_rate, None);
}
