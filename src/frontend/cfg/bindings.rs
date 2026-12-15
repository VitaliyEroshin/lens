//! Collect local definitions and reads for one graph statement.
use super::{Build, Builder, Language, Name, Node, field, named};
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

    fn bind_name(&mut self, id: usize, node: Node) -> Build<()> {
        let name = text(node, self.source);
        if self.parameters.contains(name) {
            return if self.language == Language::Rust {
                Err("parameter_shadowing")
            } else {
                Ok(())
            };
        }
        self.locals.declare(node, name, self.language)?;
        self.nodes[id].defs.push(Name::new(node, self.source));
        Ok(())
    }

    pub(super) fn bind(&mut self, id: usize, target: Node) -> Build<()> {
        let mut pending = vec![target];
        while let Some(n) = pending.pop() {
            match n.kind() {
                "type_qualifier" if self.language == Language::Cpp => {}
                "attribute" | "subscript"
                    if self.language == Language::Python =>
                {
                    self.scan_expr(id, n)?
                }
                "abstract_reference_declarator"
                    if self.language == Language::Cpp => {}
                "array_declarator" if self.language == Language::Cpp => {
                    if let Some(size) = n.child_by_field_name("size") {
                        self.scan_expr(id, size)?;
                    }
                    pending.push(field(n, "declarator")?);
                }
                "identifier" => self.bind_name(id, n)?,
                "_" | "mutable_specifier"
                    if self.language == Language::Rust => {}
                "tuple"
                | "list"
                | "pattern_list"
                | "tuple_pattern"
                | "list_pattern"
                | "list_splat_pattern"
                | "structured_binding_declarator"
                | "reference_declarator"
                | "pointer_declarator" => pending.extend(named(n)),
                _ => return Err(n.kind()),
            }
        }
        Ok(())
    }

    pub(super) fn declare(&mut self, id: usize, decl: Node) -> Build<()> {
        if decl.kind() == "function_declarator" {
            return self.direct_init(id, decl);
        }
        if matches!(decl.kind(), "init_declarator" | "declaration") {
            self.bind(id, field(decl, "declarator")?)?;
            self.scan_expr(id, field(decl, "value")?)
        } else {
            self.bind(id, decl)?;
            // A declaration without an initializer stores no explicit value.
            self.nodes[id].defs.clear();
            Ok(())
        }
    }

    pub(super) fn scan_expr(&mut self, id: usize, root: Node) -> Build<()> {
        let mut cursor = root.walk();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "list_comprehension"
                | "set_comprehension"
                | "dictionary_comprehension"
                | "generator_expression"
                | "lambda"
                    if self.language == Language::Python =>
                {
                    self.inner_reads(id, node)?
                }
                "lambda_expression"
                    if self.language == Language::Cpp
                        && node
                            .child_by_field_name("captures")
                            .is_some_and(|c| {
                                named(c).is_empty() && c.child_count() == 2
                            }) => {}
                "lambda_expression" if self.language == Language::Cpp => {
                    self.capture(id, node)?
                }
                "class_specifier" | "struct_specifier"
                    if self.language == Language::Cpp =>
                {
                    self.note("local_type");
                }
                "class_definition" if self.language == Language::Python => {
                    self.note("local_class");
                    self.bind(id, field(node, "name")?)?;
                    if let Some(bases) =
                        node.child_by_field_name("superclasses")
                    {
                        self.scan_expr(id, bases)?;
                    }
                    self.escape_names(field(node, "body")?);
                }
                "function_definition"
                    if self.language == Language::Cpp
                        && node.child_by_field_name("body").is_none()
                        && node.child_by_field_name("type").is_none() =>
                {
                    self.indexed_write(id, field(node, "declarator")?);
                }
                "function_definition" if self.language == Language::Python => {
                    self.nested_function(id, node)?
                }
                "named_expression" => {
                    self.walrus(id, node)?;
                    pending.push(field(node, "value")?);
                }
                "yield" if self.language == Language::Python => {
                    self.note("generator_resume");
                    push_operands(node, &mut cursor, &mut pending);
                }
                kind if unsupported(kind, self.language) => return Err(kind),
                "update_expression" => self.update(id, node, &mut pending)?,
                kind if is_assignment(kind) => {
                    self.assignment(id, node, &mut pending)?
                }
                "identifier" => {
                    let name = Name::new(node, self.source);
                    self.nodes[id].uses.push((name, node.start_position().row))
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
    ) -> Build<()> {
        let arg = field(node, "argument")?;
        if arg.kind() == "identifier" {
            self.nodes[id].defs.push(Name::new(arg, self.source));
        }
        pending.push(arg);
        Ok(())
    }

    fn assignment<'t>(
        &mut self,
        id: usize,
        node: Node<'t>,
        pending: &mut Vec<Node<'t>>,
    ) -> Build<()> {
        let left = field(node, "left")?;
        if node.kind() == "assignment"
            && node.child_by_field_name("right").is_none()
        {
            if left.kind() == "identifier" {
                let name = text(left, self.source);
                if !self.parameters.contains(name) {
                    self.locals.declare(left, name, self.language)?;
                }
            }
            return Ok(());
        }
        if self.language == Language::Python && is_binding(left) {
            self.bind(id, left)?;
        } else if left.kind() == "identifier" {
            self.nodes[id].defs.push(Name::new(left, self.source));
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

pub(super) fn push_operands<'t>(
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

pub(super) fn unsupported(kind: &str, language: Language) -> bool {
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
