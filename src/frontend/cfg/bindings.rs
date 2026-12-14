//! Collect local definitions and reads for one graph statement.
use super::{Builder, Language, Node, field, named};
use crate::frontend::{is_comment, text};
use tree_sitter::TreeCursor;

impl<'s> Builder<'s> {
    pub(super) fn python_parameters(&mut self, function: Node) -> Option<()> {
        for param in named(function.child_by_field_name("parameters")?) {
            let mut target = param.child_by_field_name("name").unwrap_or(param);
            while matches!(
                target.kind(),
                "typed_parameter"
                    | "list_splat_pattern"
                    | "dictionary_splat_pattern"
            ) {
                target = target.named_child(0)?;
            }
            if target.kind() == "identifier" {
                self.parameters.insert(text(target, self.source));
            }
        }
        Some(())
    }

    pub(super) fn rust_parameters(&mut self, function: Node) -> Option<()> {
        for param in named(function.child_by_field_name("parameters")?) {
            if param.kind() == "self_parameter" {
                continue;
            }
            let pattern = param.child_by_field_name("pattern")?;
            match pattern.kind() {
                "identifier" => {
                    self.parameters.insert(text(pattern, self.source));
                }
                "_" => {}
                _ => return None,
            }
        }
        Some(())
    }

    fn bind_name(&mut self, id: usize, name: &'s str) -> Result<(), ()> {
        if self.parameters.contains(name) {
            return if self.language == Language::Rust {
                Err(())
            } else {
                Ok(())
            };
        }
        if !self.locals.insert(name) && self.language != Language::Python {
            return Err(());
        }
        self.nodes[id].defs.push(name);
        Ok(())
    }

    pub(super) fn bind(&mut self, id: usize, target: Node) -> Result<(), ()> {
        let mut pending = vec![target];
        while let Some(n) = pending.pop() {
            match n.kind() {
                "identifier" => self.bind_name(id, text(n, self.source))?,
                "_" | "mutable_specifier"
                    if self.language == Language::Rust => {}
                "pattern_list"
                | "tuple_pattern"
                | "list_pattern"
                | "list_splat_pattern"
                | "structured_binding_declarator"
                | "reference_declarator"
                | "pointer_declarator" => pending.extend(named(n)),
                _ => return Err(()),
            }
        }
        Ok(())
    }

    pub(super) fn declare(&mut self, id: usize, decl: Node) -> Result<(), ()> {
        if decl.kind() == "init_declarator" {
            self.bind(id, field(decl, "declarator")?)?;
            self.scan_expr(id, field(decl, "value")?)
        } else {
            self.bind(id, decl)?;
            // A declaration without an initializer stores no explicit value.
            self.nodes[id].defs.clear();
            Ok(())
        }
    }

    pub(super) fn scan_expr(
        &mut self,
        id: usize,
        root: Node,
    ) -> Result<(), ()> {
        let mut cursor = root.walk();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            match node.kind() {
                kind if unsupported(kind, self.language) => return Err(()),
                "update_expression" => self.update(id, node, &mut pending)?,
                kind if is_assignment(kind) => {
                    self.assignment(id, node, &mut pending)?
                }
                "identifier" => {
                    self.nodes[id].uses.push(text(node, self.source))
                }
                _ => push_operands(node, &mut cursor, &mut pending),
            }
        }
        Ok(())
    }

    fn update<'t>(
        &mut self,
        id: usize,
        node: Node<'t>,
        pending: &mut Vec<Node<'t>>,
    ) -> Result<(), ()> {
        let arg = field(node, "argument")?;
        if arg.kind() == "identifier" {
            self.nodes[id].defs.push(text(arg, self.source));
        }
        pending.push(arg);
        Ok(())
    }

    fn assignment<'t>(
        &mut self,
        id: usize,
        node: Node<'t>,
        pending: &mut Vec<Node<'t>>,
    ) -> Result<(), ()> {
        let left = field(node, "left")?;
        if self.language == Language::Python && is_binding(left) {
            self.bind(id, left)?;
        } else if left.kind() == "identifier" {
            self.nodes[id].defs.push(text(left, self.source));
        } else {
            pending.push(left);
        }
        if left.kind() == "identifier" && is_compound(node) {
            pending.push(left);
        }
        pending.push(field(node, "right")?);
        Ok(())
    }
}

fn is_binding(left: Node) -> bool {
    !matches!(left.kind(), "attribute" | "subscript")
}

fn is_assignment(kind: &str) -> bool {
    matches!(
        kind,
        "assignment"
            | "compound_assignment_expr"
            | "augmented_assignment"
            | "assignment_expression"
    )
}

fn is_compound(node: Node) -> bool {
    matches!(
        node.kind(),
        "augmented_assignment" | "compound_assignment_expr"
    ) || node
        .child_by_field_name("operator")
        .is_some_and(|op| op.kind() != "=")
}

fn push_operands<'t>(
    node: Node<'t>,
    cursor: &mut TreeCursor<'t>,
    pending: &mut Vec<Node<'t>>,
) {
    if node.named_child_count() == 0 {
        return;
    }
    let label = match node.kind() {
        "attribute" => node.child_by_field_name("attribute"),
        "keyword_argument" => node.child_by_field_name("name"),
        _ => None,
    };
    pending
        .extend(node.named_children(cursor).filter(|child| {
            Some(*child) != label && !is_comment(child.kind())
        }));
}

fn unsupported(kind: &str, language: Language) -> bool {
    (language == Language::Rust && unsupported_rust(kind))
        || matches!(
            kind,
            "declaration"
                | "lambda"
                | "lambda_expression"
                | "function_definition"
                | "class_definition"
                | "class_specifier"
                | "struct_specifier"
                | "list_comprehension"
                | "set_comprehension"
                | "dictionary_comprehension"
                | "generator_expression"
                | "named_expression"
                | "yield"
                | "preproc_if"
                | "preproc_ifdef"
        )
}

fn unsupported_rust(kind: &str) -> bool {
    matches!(
        kind,
        "closure_expression"
            | "function_item"
            | "macro_invocation"
            | "match_expression"
            | "let_condition"
            | "let_chain"
            | "try_expression"
            | "async_block"
            | "unsafe_block"
            | "const_block"
            | "try_block"
            | "gen_block"
            | "if_expression"
            | "loop_expression"
            | "while_expression"
            | "for_expression"
            | "let_declaration"
            | "label"
            | "block"
    )
}
