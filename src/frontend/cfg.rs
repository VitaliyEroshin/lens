//! Lower the syntax tree directly to a per-function control-flow graph.
use super::{docstring, named};
use crate::{
    Language,
    ir::{CfgNode, ControlFlowGraph, NodeKind, VarId},
};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

mod bindings;
mod cpp;
mod dispatch;
mod exceptions;
mod expressions;
mod locals;
mod python;
use locals::{Index, Locals, Name};
type Build<T> = Result<T, &'static str>;

type Names<'s> = HashSet<&'s str>;

#[derive(Default)]
struct Statement<'s> {
    uses: Vec<(Name<'s>, usize)>,
    defs: Vec<Name<'s>>,
    successors: [Option<usize>; 2],
    exception: Option<usize>,
    kind: NodeKind,
    statement: bool,
    span: std::ops::Range<usize>,
}

#[derive(Clone, Copy, Default)]
struct Targets {
    depth: usize,
    next: Option<usize>,
    on_return: Option<usize>,
    on_break: Option<usize>,
    on_continue: Option<usize>,
}

impl Targets {
    fn before(self, next: usize) -> Self {
        Self {
            next: Some(next),
            ..self
        }
    }

    fn inside_loop(self, step: usize) -> Self {
        Self {
            next: Some(step),
            on_continue: Some(step),
            on_break: self.next,
            ..self
        }
    }

    fn successor(self, kind: &'static str) -> Build<(NodeKind, Option<usize>)> {
        Ok(match kind {
            "match_statement" | "switch_statement" | "with_statement"
            | "goto_statement" | "labeled_statement" | "global_statement"
            | "nonlocal_statement" => return Err(kind),
            "break_statement" | "break_expression" => {
                (NodeKind::Break, self.on_break)
            }
            "continue_statement" | "continue_expression" => {
                (NodeKind::Continue, self.on_continue)
            }
            "return_statement" => (NodeKind::Exit, self.on_return),
            "return_expression"
            | "co_return_statement"
            | "throw_statement"
            | "raise_statement" => (NodeKind::Exit, None),
            _ => (NodeKind::Statement, self.next),
        })
    }
}

struct Builder<'s> {
    source: &'s str,
    language: Language,
    nodes: Vec<Statement<'s>>,
    locals: Locals<'s>,
    parameters: Names<'s>,
    deferred: Names<'s>,
    handler: Option<usize>,
    ambiguous: Vec<usize>,
    notes: Vec<String>,
    labels: HashMap<&'s str, Option<usize>>,
    jumps: Vec<(usize, &'s str)>,
}

pub(super) fn build(
    function: Node,
    body: Node,
    source: &str,
    language: Language,
) -> Build<ControlFlowGraph> {
    let mut graph =
        Builder::new(source, language, function).ok_or("parameters")?;
    let entry = graph.lower(body, Targets::default())?;
    for name in std::mem::take(&mut graph.deferred) {
        if graph.locals.exclude(name) {
            graph.note("escaped_local");
        }
    }
    for (id, label) in graph.jumps.drain(..) {
        graph.nodes[id].successors[0] =
            *graph.labels.get(label).ok_or("unknown_label")?;
    }
    if !graph.ambiguous.is_empty() {
        graph.parameters = cpp::parameters(function, source);
    }
    graph.finish(entry)
}

type Entry = Build<Option<usize>>;

fn field<'t>(node: Node<'t>, name: &str) -> Build<Node<'t>> {
    node.child_by_field_name(name).ok_or("missing_operand")
}

fn children<'t>(node: Node<'t>, name: &str) -> Vec<Node<'t>> {
    let mut cursor = node.walk();
    node.children_by_field_name(name, &mut cursor).collect()
}

impl<'s> Builder<'s> {
    fn new(
        source: &'s str,
        language: Language,
        function: Node,
    ) -> Option<Self> {
        let mut graph = Self {
            source,
            language,
            nodes: Vec::new(),
            locals: Locals::default(),
            parameters: Names::new(),
            deferred: Names::new(),
            handler: None,
            ambiguous: Vec::new(),
            notes: Vec::new(),
            labels: HashMap::new(),
            jumps: Vec::new(),
        };
        match language {
            Language::Python => graph.python_parameters(function)?,
            Language::Rust => graph.rust_parameters(function)?,
            Language::Cpp => {}
        }
        Some(graph)
    }

    // Lowering runs backwards, so reads can precede their declarations.
    // Resolve local names only after all bindings are known.
    fn finish(mut self, entry: Option<usize>) -> Build<ControlFlowGraph> {
        let mut pending = std::mem::take(&mut self.ambiguous);
        pending.sort_unstable_by_key(|&i| self.nodes[i].span.start);
        for i in pending {
            self.resolve_declarator(i);
        }
        let (locals, ids) = self.locals.index();
        let nodes = self.nodes.into_iter().map(|s| s.resolve(&ids)).collect();
        Ok(ControlFlowGraph {
            entry,
            nodes,
            locals,
            notes: self.notes,
        })
    }

    fn note(&mut self, reason: &str) {
        if !self.notes.iter().any(|s| s == reason) {
            self.notes.push(reason.into());
        }
    }

    fn push(
        &mut self,
        node: Node,
        next: Option<usize>,
        kind: NodeKind,
    ) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Statement {
            successors: [next, None],
            exception: match node.kind() {
                "break_statement" | "continue_statement" | "pass_statement" => {
                    None
                }
                "return_statement" if node.named_child_count() == 0 => None,
                _ => self.handler,
            },
            kind,
            span: node.byte_range(),
            ..Statement::default()
        });
        id
    }

    // Build backwards: each statement returns the entry for its predecessor.
    fn lower(&mut self, node: Node, mut targets: Targets) -> Entry {
        if self.nodes.len() > 100_000 {
            return Err("graph_limit");
        }
        if targets.depth > 256 {
            return Err("nesting_limit");
        }
        targets.depth += 1;
        let start = self.nodes.len();
        let entry = self.lower_node(node, targets)?;
        if let Some(id) = entry
            && id >= start
            && !matches!(
                node.kind(),
                "block" | "compound_statement" | "else_clause"
            )
        {
            self.nodes[id].statement = true;
        }
        Ok(entry)
    }

    fn lower_node(&mut self, node: Node, targets: Targets) -> Entry {
        match node.kind() {
            "block" | "compound_statement" => self.block(node, targets),
            "if_statement" | "elif_clause" | "if_expression" => {
                self.branches(node, targets)
            }
            "do_statement" | "while_statement" | "for_statement"
            | "for_range_loop" | "for_expression" | "while_expression"
            | "loop_expression" => self.loop_body(node, targets),
            "attributed_statement" => self.lower(
                *named(node).last().ok_or("missing_statement")?,
                targets,
            ),
            "match_statement" => self.pattern_match(node, targets),
            "with_statement" => self.with_suite(node, targets),
            "global_statement" | "nonlocal_statement" => {
                self.escape_names(node);
                Ok(targets.next)
            }
            "switch_statement" => self.switch(node, targets),
            "preproc_if" | "preproc_ifdef" | "preproc_elif"
            | "preproc_else" => self.directive(node, targets),
            "goto_statement" | "labeled_statement" => self.jump(node, targets),
            "try_statement" => self.protected(node, targets),
            "declaration" => self.declarations(node, targets.next),
            _ => self.statement(node, targets),
        }
    }

    fn statement(&mut self, node: Node, targets: Targets) -> Entry {
        match node.kind() {
            "else_clause" => self
                .lower(*named(node).last().ok_or("missing_operand")?, targets),
            _ if self.language != Language::Rust => {
                self.simple_statement(node, targets)
            }
            "expression_statement" => self
                .lower(*named(node).first().ok_or("missing_operand")?, targets),
            "empty_statement" | "attribute_item" => Ok(targets.next),
            "try_expression" => self.propagate_error(node, targets.next),
            "let_declaration" => self.rust_binding(node, targets),
            _ => self.simple_statement(node, targets),
        }
    }

    fn propagate_error(&mut self, node: Node, next: Option<usize>) -> Entry {
        // Failure exits. Only success reaches the next statement.
        let head = self.push(node, next, NodeKind::Branch);
        self.scan_expr(head, *named(node).first().ok_or("missing_operand")?)?;
        Ok(Some(head))
    }

    fn rust_binding(&mut self, node: Node, targets: Targets) -> Entry {
        if node.child_by_field_name("alternative").is_some() {
            return Err("let_else");
        }
        let id = self.push(node, targets.next, NodeKind::Statement);
        self.bind(id, field(node, "pattern")?)?;
        match node.child_by_field_name("value") {
            // The binding exists only on the success edge.
            Some(v) if v.kind() == "try_expression" => {
                return self.lower(v, targets.before(id));
            }
            Some(v) => self.scan_expr(id, v)?,
            None => self.nodes[id].defs.clear(),
        }
        Ok(Some(id))
    }

    fn block(&mut self, node: Node, mut targets: Targets) -> Entry {
        for child in named(node).into_iter().rev() {
            if self.language == Language::Python
                && docstring(child, self.source)
            {
                continue;
            }
            targets.next = self.lower(child, targets)?;
        }
        Ok(targets.next)
    }

    fn branches(&mut self, node: Node, targets: Targets) -> Entry {
        let mut otherwise = targets.next;
        for alt in children(node, "alternative").into_iter().rev() {
            otherwise = if alt.kind() == "elif_clause" {
                self.conditional(alt, targets, otherwise)?
            } else {
                self.lower(alt, targets)?
            };
        }
        self.conditional(node, targets, otherwise)
    }

    fn conditional(
        &mut self,
        node: Node,
        targets: Targets,
        otherwise: Option<usize>,
    ) -> Entry {
        let yes = self.lower(field(node, "consequence")?, targets)?;
        let head =
            self.push(field(node, "condition")?, otherwise, NodeKind::Branch);
        self.nodes[head].successors[1] = yes;
        Ok(Some(self.condition(head, field(node, "condition")?)?))
    }

    fn condition(&mut self, head: usize, condition: Node) -> Build<usize> {
        if condition.kind() != "condition_clause" {
            self.scan_expr(head, condition)?;
            return Ok(head);
        }
        let value = field(condition, "value")?;
        let entry = if value.kind() == "declaration" {
            let id = self.push(value, Some(head), NodeKind::Statement);
            self.declare(id, value)?;
            let [name] = self.nodes[id].defs[..] else {
                return Err("condition_binding");
            };
            self.nodes[head]
                .uses
                .push((name, value.start_position().row));
            id
        } else {
            self.scan_expr(head, value)?;
            head
        };
        let Some(init) = condition.child_by_field_name("initializer") else {
            return Ok(entry);
        };
        let first = *named(init).first().ok_or("empty_initializer")?;
        if first.kind() == "declaration" {
            return self.declarations(first, Some(entry))?.ok_or("initializer");
        }
        let id = self.push(first, Some(entry), NodeKind::Statement);
        self.scan_expr(id, first)?;
        Ok(id)
    }

    fn loop_body(&mut self, node: Node, targets: Targets) -> Entry {
        let exit = match node.child_by_field_name("alternative") {
            Some(alt) => self.lower(alt, targets)?,
            None => targets.next,
        };
        let head = self.loop_head(node, exit);
        let range = loop_range(node)?;
        let test =
            if let Some(condition) = node.child_by_field_name("condition") {
                self.condition(head, condition)?
            } else {
                if range.is_none() {
                    self.nodes[head].successors[0] = None;
                }
                head
            };
        let step = self.loop_update(node, test)?;
        let start =
            self.lower(field(node, "body")?, targets.inside_loop(step))?;
        self.nodes[head].successors[1] = start;
        if node.kind() == "do_statement" {
            return Ok(start);
        }
        self.loop_entry(node, range, test, targets)
    }

    fn loop_head(&mut self, node: Node, next: Option<usize>) -> usize {
        let kind = if node.kind() == "loop_expression" {
            NodeKind::Statement
        } else {
            NodeKind::Branch
        };
        let condition = node.child_by_field_name("condition").unwrap_or(node);
        self.push(condition, next, kind)
    }

    fn loop_update(&mut self, node: Node, head: usize) -> Build<usize> {
        let Some(update) = node.child_by_field_name("update") else {
            return Ok(head);
        };
        let step = self.push(update, Some(head), NodeKind::Statement);
        self.scan_expr(step, update)?;
        Ok(step)
    }

    fn loop_entry(
        &mut self,
        node: Node,
        range: Option<Node>,
        head: usize,
        targets: Targets,
    ) -> Entry {
        let entry = match range {
            Some(range) => self.range_setup(node, range, head)?,
            None => head,
        };
        if let Some(init) = node.child_by_field_name("initializer") {
            self.lower(init, targets.before(entry))
        } else {
            Ok(Some(entry))
        }
    }

    // Evaluate the range once. Bind only on the edge entering the body.
    fn range_setup(
        &mut self,
        node: Node,
        range: Node,
        head: usize,
    ) -> Build<usize> {
        let target = node
            .child_by_field_name("left")
            .or_else(|| node.child_by_field_name("pattern"))
            .or_else(|| node.child_by_field_name("declarator"))
            .ok_or("missing_operand")?;
        let body = self.nodes[head].successors[1];
        let assignment = self.push(target, body, NodeKind::Statement);
        self.bind(assignment, target)?;
        self.nodes[head].successors[1] = Some(assignment);
        let entry = self.push(range, Some(head), NodeKind::Statement);
        self.scan_expr(entry, range)?;
        Ok(entry)
    }

    fn declarations(&mut self, node: Node, mut next: Option<usize>) -> Entry {
        for decl in children(node, "declarator").into_iter().rev() {
            if decl.kind() == "init_declarator"
                && field(decl, "declarator")?.kind() == "function_declarator"
            {
                let id = self.push(node, next, NodeKind::Statement);
                self.indexed_write(id, field(node, "type")?);
                self.indexed_write(id, field(decl, "declarator")?);
                self.scan_expr(id, field(decl, "value")?)?;
                next = Some(id);
                continue;
            }
            let id = self.push(decl, next, NodeKind::Statement);
            self.declare(id, decl)?;
            next = Some(id);
        }
        Ok(next)
    }

    fn simple_statement(&mut self, node: Node, targets: Targets) -> Entry {
        let (kind, next) = targets.successor(node.kind())?;
        let id = self.push(node, next, kind);
        self.scan_expr(id, node)?;
        Ok(Some(id))
    }
}

fn loop_range(node: Node) -> Build<Option<Node>> {
    if node.kind() == "for_expression" {
        Ok(Some(field(node, "value")?))
    } else {
        Ok(node.child_by_field_name("right"))
    }
}

impl Statement<'_> {
    fn resolve(self, ids: &Index<'_>) -> CfgNode {
        let (uses, use_lines): (Vec<_>, Vec<_>) = self
            .uses
            .into_iter()
            .filter_map(|(name, row)| Some((ids.resolve(name)?, row)))
            .unzip();
        let defs = self
            .defs
            .into_iter()
            .filter_map(|name| ids.resolve(name))
            .collect();
        CfgNode {
            span: self.span,
            kind: self.kind,
            statement: self.statement,
            uses: uses.into(),
            use_lines: use_lines.into(),
            defs,
            successors: self.successors,
            exception: self.exception,
        }
    }
}
