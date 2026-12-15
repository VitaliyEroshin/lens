//! Mark syntax on the existing token walk. Each counter deduplicates rows.
use super::{Context, Language, Node};

#[derive(Default)]
pub(super) struct Lines {
    pub code: usize,
    pub exceptions: usize,
    pub wraps: usize,
    last_code: Option<usize>,
    last_exception: Option<usize>,
    last_wrap: Option<usize>,
}

impl Lines {
    pub fn record(&mut self, row: usize, ctx: Context, first: bool) -> bool {
        if ctx.in_exception && self.last_exception != Some(row) {
            self.last_exception = Some(row);
            self.exceptions += 1;
        }
        if first && ctx.continues(row) && self.last_wrap != Some(row) {
            self.last_wrap = Some(row);
            self.wraps += 1;
        }
        if self.last_code == Some(row) {
            return false;
        }
        self.last_code = Some(row);
        self.code += 1;
        true
    }
}

impl Context {
    fn continues(self, row: usize) -> bool {
        self.expression_start.is_some_and(|start| row > start)
            && self.literal_start.is_none_or(|start| row == start)
    }

    pub(super) fn enter_lines(&mut self, n: Node, kind: &str, lang: Language) {
        self.in_exception |= matches!(
            kind,
            "raise_statement" | "throw_statement" | "throw_expression"
        );
        if self.literal_start.is_some() {
            return;
        }
        if boundary(kind) {
            self.expression_start = None;
        } else if self.expression_start.is_none() && expression(kind, lang) {
            self.expression_start = Some(n.start_position().row);
        }
        if literal(kind) {
            self.literal_start = Some(n.start_position().row);
        }
    }
}

fn boundary(kind: &str) -> bool {
    matches!(
        kind,
        "compound_statement"
            | "field_declaration_list"
            | "parameter_list"
            | "block"
            | "parameters"
            | "lambda_parameters"
            | "else_clause"
            | "match_block"
            | "closure_parameters"
            | "line_continuation"
    )
}

fn literal(kind: &str) -> bool {
    matches!(
        kind,
        "string" | "char_literal" | "string_literal" | "raw_string_literal"
    )
}

fn expression(kind: &str, lang: Language) -> bool {
    match lang {
        Language::Cpp => {
            kind.ends_with("_expression")
                || matches!(
                    kind,
                    "condition_clause"
                        | "initializer_list"
                        | "concatenated_string"
                )
        }
        Language::Rust => {
            kind.ends_with("_expression") || kind == "macro_invocation"
        }
        Language::Python => python_expression(kind),
    }
}

fn python_expression(kind: &str) -> bool {
    matches!(
        kind,
        "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
            | "attribute"
            | "await"
            | "binary_operator"
            | "boolean_operator"
            | "call"
            | "comparison_operator"
            | "concatenated_string"
            | "conditional_expression"
            | "dictionary"
            | "expression_list"
            | "lambda"
            | "list"
            | "named_expression"
            | "not_operator"
            | "parenthesized_expression"
            | "set"
            | "subscript"
            | "tuple"
            | "unary_operator"
    )
}

pub(super) fn exception_header(kind: &str) -> bool {
    matches!(
        kind,
        "try_statement"
            | "except_clause"
            | "except_group_clause"
            | "catch_clause"
            | "finally_clause"
    )
}

pub(super) fn exception_body(kind: &str) -> bool {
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
