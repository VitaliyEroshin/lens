use crate::{File, Function, Language, flow};
use std::sync::OnceLock;
use tree_sitter::Node;

// Node::kind() validates the same C strings on each visit. Resolve the
// grammar's symbol table once, including aliases, and index it by kind_id.
fn kind_names(language: Language, root: Node) -> &'static [&'static str] {
    static PYTHON: OnceLock<Vec<&str>> = OnceLock::new();
    static CPP: OnceLock<Vec<&str>> = OnceLock::new();
    let table = match language {
        Language::Python => &PYTHON,
        Language::Cpp => &CPP,
    };
    table.get_or_init(|| {
        let grammar = root.language();
        (0..grammar.node_kind_count())
            .map(|id| grammar.node_kind_for_id(id as u16).unwrap_or(""))
            .collect()
    })
}

pub(crate) fn text<'s>(node: Node, source: &'s str) -> &'s str {
    &source[node.byte_range()]
}

pub(crate) fn named(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| n.kind() != "comment")
        .collect()
}

pub(crate) fn docstring(node: Node, source: &str) -> bool {
    if node.kind() != "expression_statement"
        || !matches!(
            node.named_child(0).map(|child| child.kind()),
            Some("string" | "concatenated_string" | "parenthesized_expression")
        )
        || node
            .prev_named_sibling()
            .is_some_and(|n| n.kind() != "comment")
    {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind() != "module"
        && !(parent.kind() == "block"
            && parent.parent().is_some_and(|n| {
                matches!(n.kind(), "function_definition" | "class_definition")
            }))
    {
        return false;
    }
    if named(parent).first() != Some(&node) {
        return false;
    }
    let mut pending = vec![node];
    while let Some(n) = pending.pop() {
        match n.kind() {
            "expression_statement"
            | "parenthesized_expression"
            | "concatenated_string" => pending.extend(named(n)),
            "string" => {
                let prefix =
                    text(n, source).split(['\'', '"']).next().unwrap_or("");
                if !matches!(prefix, "" | "u" | "U" | "r" | "R") {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn function_name<'s>(node: Node, source: &'s str) -> Option<&'s str> {
    if let Some(name) = node.child_by_field_name("name") {
        return Some(text(name, source));
    }
    let mut item = node.child_by_field_name("declarator")?;
    loop {
        if let Some(child) = item.child_by_field_name("declarator") {
            item = child;
        } else if matches!(
            item.kind(),
            "reference_declarator" | "parenthesized_declarator"
        ) {
            item = *named(item).last()?;
        } else {
            return Some(text(item, source));
        }
    }
}

fn signature_end(node: Node) -> usize {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .find(|n| {
            matches!(
                n.kind(),
                ":" | "block"
                    | "compound_statement"
                    | "field_initializer_list"
                    | "try_statement"
            )
        })
        .map_or(node.end_byte(), |n| n.start_byte())
}

fn is_loop(kind: &str) -> bool {
    matches!(
        kind,
        "for_statement"
            | "for_range_loop"
            | "while_statement"
            | "do_statement"
            | "for_in_clause"
    )
}

fn decision(node: Node, kind: &str, source: &str, language: Language) -> bool {
    match kind {
        "for_statement" if language == Language::Cpp => {
            node.child_by_field_name("condition").is_some()
        }
        "if_statement"
        | "elif_clause"
        | "conditional_expression"
        | "except_clause"
        | "except_group_clause"
        | "catch_clause"
        | "boolean_operator"
        | "if_clause" => true,
        "case_statement" => node.child_by_field_name("value").is_some(),
        "case_clause" => {
            node.named_child(0).is_some_and(|n| text(n, source) != "_")
        }
        "binary_expression" => node
            .child_by_field_name("operator")
            .is_some_and(|n| matches!(n.kind(), "&&" | "||" | "and" | "or")),
        kind => is_loop(kind),
    }
}

#[derive(Clone, Copy, Default)]
struct Context {
    owner: Option<usize>,
    signature_end: usize,
    loop_depth: usize,
    in_exception: bool,
    in_lambda: bool,
}

struct Measured {
    function: Function,
    last_line: Option<usize>,
    last_exception: Option<usize>,
}

pub(crate) fn measure(
    path: &str,
    language: Language,
    source: &str,
    root: Node,
) -> Result<File, String> {
    let mut functions: Vec<Measured> = Vec::new();
    let mut sloc = 0;
    let mut exceptions_sloc = 0;
    let mut last_line = None;
    let mut last_exception = None;
    let separator = if language == Language::Python {
        "."
    } else {
        "::"
    };
    let mut scopes = Vec::new();
    let names = kind_names(language, root);
    let mut cursor = root.walk();
    let mut pending = vec![(root, Context::default(), 0)];
    while let Some((node, mut ctx, scope_depth)) = pending.pop() {
        scopes.truncate(scope_depth);
        let kind = names
            .get(node.kind_id() as usize)
            .copied()
            .unwrap_or("ERROR");
        if node.is_error()
            || node.is_missing()
            || (kind == "block" && node.child_count() == 0)
        {
            let at = node.start_position();
            return Err(format!(
                "{path}:{}:{}: {language:?} parse error",
                at.row + 1,
                at.column + 1
            ));
        }
        if kind == "comment"
            || (language == Language::Python
                && kind == "expression_statement"
                && docstring(node, source))
        {
            continue;
        }
        if kind == "function_definition"
            && let Some(body) = node.child_by_field_name("body")
            && let Some(name) = function_name(node, source)
        {
            scopes.push(name);
            let name = if name.starts_with("::") {
                name.trim_start_matches("::").to_owned()
            } else {
                scopes.join(separator)
            };
            ctx = Context {
                owner: Some(functions.len()),
                signature_end: signature_end(node),
                ..Context::default()
            };
            functions.push(Measured {
                function: Function {
                    name,
                    start: node.start_position().row + 1,
                    end: node.end_position().row + 1,
                    sloc: 0,
                    code_chars: 0,
                    signature_chars: 0,
                    body_chars: 0,
                    cc: 1,
                    loops: 0,
                    loop_depth: 0,
                    calls: 0,
                    exits: 0,
                    exceptions_sloc: 0,
                    state: flow::analyze(node, body, source, language),
                },
                last_line: None,
                last_exception: None,
            });
        } else if matches!(
            kind,
            "namespace_definition"
                | "class_definition"
                | "class_specifier"
                | "struct_specifier"
                | "union_specifier"
        ) && let Some(name) = node.child_by_field_name("name")
        {
            scopes.push(text(name, source));
        }
        ctx.in_lambda |= matches!(kind, "lambda" | "lambda_expression");
        if let Some(index) = ctx.owner
            && node.is_named()
            && !ctx.in_lambda
            && node.start_byte() >= ctx.signature_end
        {
            let f = &mut functions[index].function;
            f.cc += usize::from(decision(node, kind, source, language));
            f.calls += usize::from(matches!(kind, "call" | "call_expression"));
            f.exits += usize::from(matches!(
                kind,
                "return_statement"
                    | "co_return_statement"
                    | "raise_statement"
                    | "throw_statement"
                    | "break_statement"
                    | "continue_statement"
            ));
            if is_loop(kind) {
                ctx.loop_depth += 1;
                f.loops += 1;
                f.loop_depth = f.loop_depth.max(ctx.loop_depth);
            }
            if matches!(
                kind,
                "list_comprehension"
                    | "set_comprehension"
                    | "dictionary_comprehension"
                    | "generator_expression"
            ) {
                let depth = named(node)
                    .iter()
                    .filter(|n| n.kind() == "for_in_clause")
                    .count();
                f.loop_depth = f.loop_depth.max(ctx.loop_depth + depth);
            }
        }
        ctx.in_exception |= matches!(
            kind,
            "raise_statement" | "throw_statement" | "throw_expression"
        );
        if node.child_count() > 0 {
            let header = matches!(
                kind,
                "try_statement"
                    | "except_clause"
                    | "except_group_clause"
                    | "catch_clause"
                    | "finally_clause"
            );
            let start = pending.len();
            for child in node.children(&mut cursor) {
                let mut next = ctx;
                next.in_exception |= header
                    && !matches!(
                        child.kind(),
                        "block"
                            | "compound_statement"
                            | "except_clause"
                            | "catch_clause"
                            | "finally_clause"
                            | "else_clause"
                    );
                pending.push((child, next, scopes.len()));
            }
            pending[start..].reverse();
            continue;
        }
        let token = text(node, source);
        let mut chars = 0;
        for (offset, line) in token.split('\n').enumerate() {
            let count = line.chars().filter(|c| !c.is_whitespace()).count();
            if count == 0 {
                continue;
            }
            chars += count;
            let row = node.start_position().row + offset;
            if last_line != Some(row) {
                sloc += 1;
                last_line = Some(row)
            }
            if ctx.in_exception && last_exception != Some(row) {
                exceptions_sloc += 1;
                last_exception = Some(row)
            }
            if let Some(index) = ctx.owner {
                let m = &mut functions[index];
                if m.last_line != Some(row) {
                    m.function.sloc += 1;
                    m.last_line = Some(row)
                }
                if ctx.in_exception && m.last_exception != Some(row) {
                    m.function.exceptions_sloc += 1;
                    m.last_exception = Some(row)
                }
            }
        }
        if let Some(index) = ctx.owner {
            let f = &mut functions[index].function;
            f.code_chars += chars;
            if node.start_byte() < ctx.signature_end {
                f.signature_chars += chars
            } else {
                f.body_chars += chars
            }
        }
    }
    Ok(File {
        path: path.to_owned(),
        loc: source.lines().count(),
        sloc,
        exceptions_sloc,
        functions: functions.into_iter().map(|m| m.function).collect(),
    })
}
