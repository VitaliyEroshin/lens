//! Lower the syntax tree directly to a per-function control-flow graph.
use super::{docstring, named};
use crate::{
    Language,
    ir::{CfgNode, ControlFlowGraph, NodeKind, VarId},
};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

mod bindings;

type Names<'s> = HashSet<&'s str>;

#[derive(Default)]
struct Statement<'s> {
    uses: Vec<&'s str>,
    defs: Vec<&'s str>,
    successors: [Option<usize>; 2],
    kind: NodeKind,
    span: std::ops::Range<usize>,
}

#[derive(Clone, Copy, Default)]
struct Targets {
    depth: usize,
    next: Option<usize>,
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

    fn successor(self, kind: &str) -> Result<(NodeKind, Option<usize>), ()> {
        Ok(match kind {
            "try_statement" | "match_statement" | "switch_statement"
            | "do_statement" | "with_statement" | "goto_statement"
            | "labeled_statement" | "global_statement"
            | "nonlocal_statement" => return Err(()),
            "break_statement" | "break_expression" => {
                (NodeKind::Break, self.on_break)
            }
            "continue_statement" | "continue_expression" => {
                (NodeKind::Continue, self.on_continue)
            }
            "return_statement"
            | "return_expression"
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
    locals: Names<'s>,
    parameters: Names<'s>,
}

pub(super) fn build(
    function: Node,
    body: Node,
    source: &str,
    language: Language,
) -> Option<ControlFlowGraph> {
    let mut graph = Builder::new(source, language, function)?;
    let entry = graph.lower(body, Targets::default()).ok()?;
    Some(graph.finish(entry))
}

type Entry = Result<Option<usize>, ()>;

fn field<'t>(node: Node<'t>, name: &str) -> Result<Node<'t>, ()> {
    node.child_by_field_name(name).ok_or(())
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
            locals: Names::new(),
            parameters: Names::new(),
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
    fn finish(self, entry: Option<usize>) -> ControlFlowGraph {
        let mut names: Vec<_> = self.locals.into_iter().collect();
        names.sort_unstable();
        let ids = names.iter().enumerate().map(|(i, &s)| (s, i)).collect();
        let nodes = self.nodes.into_iter().map(|s| s.resolve(&ids)).collect();
        let locals = names.into_iter().map(str::to_owned).collect();
        ControlFlowGraph {
            entry,
            nodes,
            locals,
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
            kind,
            span: node.byte_range(),
            ..Statement::default()
        });
        id
    }

    // Build backwards: each statement returns the entry for its predecessor.
    fn lower(&mut self, node: Node, mut targets: Targets) -> Entry {
        if targets.depth > 256 {
            return Err(());
        }
        targets.depth += 1;
        match node.kind() {
            "block" | "compound_statement" => self.block(node, targets),
            "if_statement" | "elif_clause" | "if_expression" => {
                self.branches(node, targets)
            }
            "while_statement" | "for_statement" | "for_range_loop"
            | "for_expression" | "while_expression" | "loop_expression" => {
                self.loop_body(node, targets)
            }
            "declaration" => self.declarations(node, targets.next),
            _ => self.statement(node, targets),
        }
    }

    fn statement(&mut self, node: Node, targets: Targets) -> Entry {
        match node.kind() {
            "else_clause" => {
                self.lower(*named(node).last().ok_or(())?, targets)
            }
            _ if self.language != Language::Rust => {
                self.simple_statement(node, targets)
            }
            "expression_statement" => {
                self.lower(*named(node).first().ok_or(())?, targets)
            }
            "empty_statement" | "attribute_item" => Ok(targets.next),
            "try_expression" => self.propagate_error(node, targets.next),
            "let_declaration" => self.rust_binding(node, targets),
            _ => self.simple_statement(node, targets),
        }
    }

    fn propagate_error(&mut self, node: Node, next: Option<usize>) -> Entry {
        // Failure exits. Only success reaches the next statement.
        let head = self.push(node, next, NodeKind::Branch);
        self.scan_expr(head, *named(node).first().ok_or(())?)?;
        Ok(Some(head))
    }

    fn rust_binding(&mut self, node: Node, targets: Targets) -> Entry {
        if node.child_by_field_name("alternative").is_some() {
            return Err(());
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
        self.scan_expr(head, field(node, "condition")?)?;
        Ok(Some(head))
    }

    fn loop_body(&mut self, node: Node, targets: Targets) -> Entry {
        if node.child_by_field_name("alternative").is_some() {
            return Err(());
        }
        let head = self.loop_head(node, targets.next);
        let step = self.loop_update(node, head)?;
        let range = loop_range(node)?;
        if let Some(condition) = node.child_by_field_name("condition") {
            self.scan_expr(head, condition)?;
        } else if range.is_none() {
            self.nodes[head].successors[0] = None;
        }
        let inner = targets.inside_loop(step);
        let start = self.lower(field(node, "body")?, inner)?;
        self.nodes[head].successors[1] = start;
        self.loop_entry(node, range, head, targets)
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

    fn loop_update(&mut self, node: Node, head: usize) -> Result<usize, ()> {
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
    ) -> Result<usize, ()> {
        let target = node
            .child_by_field_name("left")
            .or_else(|| node.child_by_field_name("pattern"))
            .or_else(|| node.child_by_field_name("declarator"))
            .ok_or(())?;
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

fn loop_range(node: Node) -> Result<Option<Node>, ()> {
    if node.kind() == "for_expression" {
        Ok(Some(field(node, "value")?))
    } else {
        Ok(node.child_by_field_name("right"))
    }
}

impl Statement<'_> {
    fn resolve(self, ids: &HashMap<&str, VarId>) -> CfgNode {
        let resolve = |names: Vec<&str>| {
            names
                .into_iter()
                .filter_map(|s| ids.get(s).copied())
                .collect()
        };
        CfgNode {
            span: self.span,
            kind: self.kind,
            uses: resolve(self.uses),
            defs: resolve(self.defs),
            successors: self.successors,
        }
    }
}
