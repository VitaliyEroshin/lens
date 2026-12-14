mod cfg;

use crate::{
    Language,
    ir::{File, Function},
};
use std::sync::OnceLock;
use tree_sitter::Node;

// Node::kind() validates the same C strings on each visit. Resolve the
// grammar's symbol table once, including aliases, and index it by kind_id.
fn kind_names(language: Language, root: Node) -> &'static [&'static str] {
    static PYTHON: OnceLock<Vec<&str>> = OnceLock::new();
    static CPP: OnceLock<Vec<&str>> = OnceLock::new();
    static RUST: OnceLock<Vec<&str>> = OnceLock::new();
    let table = match language {
        Language::Python => &PYTHON,
        Language::Cpp => &CPP,
        Language::Rust => &RUST,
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

pub(crate) fn is_comment(kind: &str) -> bool {
    matches!(kind, "comment" | "line_comment" | "block_comment")
}

pub(crate) fn named(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|n| !is_comment(n.kind()))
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
    is_first_statement(node) && is_plain_string(node, source)
}

fn is_first_statement(node: Node) -> bool {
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
    named(parent).first() == Some(&node)
}

fn is_plain_string(node: Node, source: &str) -> bool {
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
            | "while_expression"
            | "for_expression"
            | "loop_expression"
    )
}

fn decision(node: Node, kind: &str, source: &str, language: Language) -> bool {
    match kind {
        "for_statement" if language == Language::Cpp => {
            node.child_by_field_name("condition").is_some()
        }
        "loop_expression" => false,
        "match_arm" => node
            .child_by_field_name("pattern")
            .and_then(|p| p.child(0))
            .is_some_and(|pattern| pattern.kind() != "_"),
        "match_pattern" => node.child_by_field_name("condition").is_some(),
        "let_declaration" => node.child_by_field_name("alternative").is_some(),
        _ => {
            is_branch(kind)
                || is_loop(kind)
                || is_decision_expression(node, kind, source)
        }
    }
}

fn is_branch(kind: &str) -> bool {
    matches!(
        kind,
        "if_expression"
            | "try_expression"
            | "if_statement"
            | "elif_clause"
            | "conditional_expression"
            | "except_clause"
            | "except_group_clause"
            | "catch_clause"
            | "boolean_operator"
            | "if_clause"
    )
}

fn is_decision_expression(node: Node, kind: &str, source: &str) -> bool {
    match kind {
        "case_statement" => node.child_by_field_name("value").is_some(),
        "case_clause" => {
            node.named_child(0).is_some_and(|n| text(n, source) != "_")
        }
        "binary_expression" => node
            .child_by_field_name("operator")
            .is_some_and(|n| matches!(n.kind(), "&&" | "||" | "and" | "or")),
        _ => false,
    }
}

#[derive(Clone, Copy, Default)]
struct Context {
    scope_depth: usize,
    owner: Option<usize>,
    signature_end: usize,
    loop_depth: usize,
    in_exception: bool,
    in_lambda: bool,
}

#[derive(Default)]
struct Lines {
    code: usize,
    exceptions: usize,
    last_code: Option<usize>,
    last_exception: Option<usize>,
}

impl Lines {
    fn record(&mut self, row: usize, exception: bool) {
        if self.last_code != Some(row) {
            self.last_code = Some(row);
            self.code += 1;
        }
        if exception && self.last_exception != Some(row) {
            self.last_exception = Some(row);
            self.exceptions += 1;
        }
    }
}

struct PendingFunction {
    function: Function,
    lines: Lines,
}

impl PendingFunction {
    fn finish(mut self) -> Function {
        self.function.sloc = self.lines.code;
        self.function.exceptions_sloc = self.lines.exceptions;
        self.function
    }
}

struct Extractor<'s> {
    language: Language,
    source: &'s str,
    scopes: Vec<&'s str>,
    functions: Vec<PendingFunction>,
    lines: Lines,
}

pub(crate) fn extract(
    path: &str,
    language: Language,
    source: &str,
    root: Node,
) -> Result<File, String> {
    let mut extractor = Extractor {
        language,
        source,
        scopes: Vec::new(),
        functions: Vec::new(),
        lines: Lines::default(),
    };
    extractor.walk(path, root)?;
    Ok(extractor.finish(path))
}

impl<'s> Extractor<'s> {
    fn finish(self, path: &str) -> File {
        File {
            path: path.to_owned(),
            loc: self.source.lines().count(),
            sloc: self.lines.code,
            exceptions_sloc: self.lines.exceptions,
            functions: self
                .functions
                .into_iter()
                .map(PendingFunction::finish)
                .collect(),
        }
    }

    fn walk(&mut self, path: &str, root: Node) -> Result<(), String> {
        let names = kind_names(self.language, root);
        let mut cursor = root.walk();
        let mut pending = vec![(root, Context::default())];
        while let Some((node, mut ctx)) = pending.pop() {
            let id = node.kind_id() as usize;
            let kind = names.get(id).copied().unwrap_or("ERROR");
            if self.skip(path, node, kind)? {
                continue;
            }
            self.enter_scope(node, kind, &mut ctx);
            self.record_structure(node, kind, &mut ctx);
            if node.child_count() == 0 {
                self.record_token(node, ctx);
            } else {
                push_children(node, kind, ctx, &mut cursor, &mut pending);
            }
        }
        Ok(())
    }

    fn skip(&self, path: &str, node: Node, kind: &str) -> Result<bool, String> {
        if node.is_error()
            || node.is_missing()
            || (kind == "block" && node.child_count() == 0)
        {
            let at = node.start_position();
            return Err(format!(
                "{path}:{}:{}: {:?} parse error",
                at.row + 1,
                at.column + 1,
                self.language
            ));
        }
        Ok(is_comment(kind)
            || (self.language == Language::Python
                && kind == "expression_statement"
                && docstring(node, self.source)))
    }

    fn enter_scope(&mut self, node: Node, kind: &str, ctx: &mut Context) {
        self.scopes.truncate(ctx.scope_depth);
        if matches!(kind, "function_definition" | "function_item")
            && let Some(body) = node.child_by_field_name("body")
            && let Some(name) = function_name(node, self.source)
        {
            *ctx = Context {
                owner: Some(self.functions.len()),
                signature_end: signature_end(node),
                ..Context::default()
            };
            self.start_function(node, body, name);
        } else if let Some(name) = scope_name(node, kind) {
            self.scopes.push(text(name, self.source));
        }
        ctx.scope_depth = self.scopes.len();
    }

    fn qualified_name(&self, name: &str) -> String {
        let separator = if self.language == Language::Python {
            "."
        } else {
            "::"
        };
        if name.starts_with("::") {
            name.trim_start_matches("::").to_owned()
        } else {
            self.scopes.join(separator)
        }
    }

    fn start_function(&mut self, node: Node, body: Node, name: &'s str) {
        self.scopes.push(name);
        let function = Function {
            name: self.qualified_name(name),
            start: node.start_position().row + 1,
            end: node.end_position().row + 1,
            cfg: cfg::build(node, body, self.source, self.language),
            ..Function::default()
        };
        self.functions.push(PendingFunction {
            function,
            lines: Lines::default(),
        });
    }

    fn record_structure(&mut self, node: Node, kind: &str, ctx: &mut Context) {
        let Some(index) = ctx.enter_body(node, kind) else {
            return;
        };
        let f = &mut self.functions[index].function;
        f.decisions +=
            usize::from(decision(node, kind, self.source, self.language));
        f.calls += usize::from(matches!(kind, "call" | "call_expression"));
        f.exits += usize::from(is_exit(kind));
        record_loops(f, ctx, node, kind);
    }

    fn record_token(&mut self, node: Node, ctx: Context) {
        let chars = self.record_lines(node, ctx);
        if let Some(i) = ctx.owner {
            let f = &mut self.functions[i].function;
            if node.start_byte() < ctx.signature_end {
                f.signature_chars += chars;
            } else {
                f.body_chars += chars;
            }
        }
    }

    fn record_lines(&mut self, node: Node, ctx: Context) -> usize {
        let mut chars = 0;
        for (offset, line) in text(node, self.source).split('\n').enumerate() {
            let count = line.chars().filter(|c| !c.is_whitespace()).count();
            if count == 0 {
                continue;
            }
            chars += count;
            let row = node.start_position().row + offset;
            self.lines.record(row, ctx.in_exception);
            if let Some(i) = ctx.owner {
                self.functions[i].lines.record(row, ctx.in_exception);
            }
        }
        chars
    }
}

fn scope_name<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    match kind {
        "impl_item" => node.child_by_field_name("type"),
        "mod_item"
        | "trait_item"
        | "namespace_definition"
        | "class_definition"
        | "class_specifier"
        | "struct_specifier"
        | "union_specifier" => node.child_by_field_name("name"),
        _ => None,
    }
}

fn is_exit(kind: &str) -> bool {
    matches!(
        kind,
        "return_statement"
            | "co_return_statement"
            | "raise_statement"
            | "throw_statement"
            | "break_statement"
            | "continue_statement"
            | "return_expression"
            | "break_expression"
            | "continue_expression"
            | "try_expression"
    )
}

fn record_loops(f: &mut Function, ctx: &mut Context, node: Node, kind: &str) {
    if is_loop(kind) {
        ctx.loop_depth += 1;
        f.loops += 1;
        f.loop_depth = f.loop_depth.max(ctx.loop_depth);
    } else if matches!(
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

fn push_children<'t>(
    node: Node<'t>,
    kind: &str,
    ctx: Context,
    cursor: &mut tree_sitter::TreeCursor<'t>,
    pending: &mut Vec<(Node<'t>, Context)>,
) {
    let header = is_exception_header(kind);
    let start = pending.len();
    for child in node.children(cursor) {
        let mut next = ctx;
        next.in_exception |= header && !is_exception_body(child.kind());
        pending.push((child, next));
    }
    pending[start..].reverse();
}

fn is_exception_body(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "compound_statement"
            | "except_clause"
            | "catch_clause"
            | "finally_clause"
            | "else_clause"
    )
}

fn is_exception_header(kind: &str) -> bool {
    matches!(
        kind,
        "try_statement"
            | "except_clause"
            | "except_group_clause"
            | "catch_clause"
            | "finally_clause"
    )
}

impl Context {
    fn enter_body(&mut self, node: Node, kind: &str) -> Option<usize> {
        self.in_exception |= matches!(
            kind,
            "raise_statement" | "throw_statement" | "throw_expression"
        );
        self.in_lambda |= matches!(
            kind,
            "lambda" | "lambda_expression" | "closure_expression"
        );
        if node.is_named()
            && !self.in_lambda
            && node.start_byte() >= self.signature_end
        {
            self.owner
        } else {
            None
        }
    }
}
