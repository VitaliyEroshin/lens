//! Backward may-liveness on a per-function graph. Unsupported control flow
//! leaves state unavailable while preserving the structural measurements.
use crate::{
    Language, State, ratio,
    syntax::{docstring, named, text},
};
use std::collections::{HashMap, HashSet, VecDeque};
use tree_sitter::Node;

type Names<'s> = HashSet<&'s str>;

#[derive(Default)]
struct Statement<'s> {
    uses: Vec<&'s str>,
    defs: Vec<&'s str>,
    successors: [Option<usize>; 2],
    branch: bool,
}

#[derive(Clone, Copy, Default)]
struct Targets {
    next: Option<usize>,
    on_break: Option<usize>,
    on_continue: Option<usize>,
}

struct Graph<'s> {
    source: &'s str,
    language: Language,
    nodes: Vec<Statement<'s>>,
    locals: Names<'s>,
    parameters: Names<'s>,
}

pub(crate) fn analyze(
    function: Node,
    body: Node,
    source: &str,
    language: Language,
) -> Option<State> {
    let mut graph = Graph {
        source,
        language,
        nodes: Vec::new(),
        locals: Names::new(),
        parameters: Names::new(),
    };
    if language == Language::Python {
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
                graph.parameters.insert(text(target, source));
            }
        }
    }
    let entry = graph.lower(body, Targets::default(), 0).ok()?;
    Some(graph.solve(entry))
}

impl<'s> Graph<'s> {
    fn push(&mut self, next: Option<usize>, branch: bool) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Statement {
            successors: [next, None],
            branch,
            ..Statement::default()
        });
        id
    }

    fn lower(
        &mut self,
        node: Node,
        targets: Targets,
        depth: usize,
    ) -> Result<Option<usize>, ()> {
        if depth > 256 {
            return Err(());
        }
        let field = |key| node.child_by_field_name(key).ok_or(());
        match node.kind() {
            "block" | "compound_statement" => {
                let mut next = targets.next;
                for child in named(node).into_iter().rev() {
                    if self.language == Language::Python
                        && docstring(child, self.source)
                    {
                        continue;
                    }
                    next = self.lower(
                        child,
                        Targets { next, ..targets },
                        depth + 1,
                    )?;
                }
                Ok(next)
            }
            "else_clause" => {
                self.lower(*named(node).last().ok_or(())?, targets, depth + 1)
            }
            "if_statement" | "elif_clause" => {
                let mut otherwise = targets.next;
                let mut cursor = node.walk();
                for alternative in node
                    .children_by_field_name("alternative", &mut cursor)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    if alternative.kind() == "elif_clause" {
                        otherwise = self.conditional(
                            alternative,
                            targets,
                            otherwise,
                            depth + 1,
                        )?;
                    } else {
                        otherwise =
                            self.lower(alternative, targets, depth + 1)?;
                    }
                }
                self.conditional(node, targets, otherwise, depth)
            }
            "while_statement" | "for_statement" | "for_range_loop" => {
                if node.child_by_field_name("alternative").is_some() {
                    return Err(());
                }
                let head = self.push(targets.next, true);
                let mut step = head;
                if let Some(update) = node.child_by_field_name("update") {
                    step = self.push(Some(head), false);
                    self.expression(step, update)?;
                }
                let iterable = node.child_by_field_name("right");
                if let Some(condition) = node.child_by_field_name("condition") {
                    self.expression(head, condition)?;
                } else if iterable.is_none() {
                    self.nodes[head].successors[0] = None;
                }
                let inner = Targets {
                    next: Some(step),
                    on_continue: Some(step),
                    on_break: targets.next,
                };
                let start = self.lower(field("body")?, inner, depth + 1)?;
                let mut entry = head;
                if let Some(range) = iterable {
                    // Evaluate the range once. An empty iteration must preserve
                    // the old target value on the edge that exits the loop.
                    let assignment = self.push(start, false);
                    let target = node
                        .child_by_field_name("left")
                        .or_else(|| node.child_by_field_name("declarator"))
                        .ok_or(())?;
                    self.bind(assignment, target)?;
                    self.nodes[head].successors[1] = Some(assignment);
                    entry = self.push(Some(head), false);
                    self.expression(entry, range)?;
                } else {
                    self.nodes[head].successors[1] = start;
                }
                if let Some(init) = node.child_by_field_name("initializer") {
                    self.lower(
                        init,
                        Targets {
                            next: Some(entry),
                            ..targets
                        },
                        depth + 1,
                    )
                } else {
                    Ok(Some(entry))
                }
            }
            "declaration" => {
                let mut cursor = node.walk();
                let mut next = targets.next;
                for decl in node
                    .children_by_field_name("declarator", &mut cursor)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    let id = self.push(next, false);
                    self.declare(id, decl)?;
                    next = Some(id);
                }
                Ok(next)
            }
            "try_statement" | "match_statement" | "switch_statement"
            | "do_statement" | "with_statement" | "goto_statement"
            | "labeled_statement" | "global_statement"
            | "nonlocal_statement" => Err(()),
            _ => {
                let next = match node.kind() {
                    "break_statement" => targets.on_break,
                    "continue_statement" => targets.on_continue,
                    "return_statement"
                    | "co_return_statement"
                    | "throw_statement"
                    | "raise_statement" => None,
                    _ => targets.next,
                };
                let id = self.push(next, false);
                self.expression(id, node)?;
                Ok(Some(id))
            }
        }
    }

    fn conditional(
        &mut self,
        node: Node,
        targets: Targets,
        otherwise: Option<usize>,
        depth: usize,
    ) -> Result<Option<usize>, ()> {
        let yes = self.lower(
            node.child_by_field_name("consequence").ok_or(())?,
            targets,
            depth + 1,
        )?;
        let head = self.push(otherwise, true);
        self.nodes[head].successors[1] = yes;
        self.expression(
            head,
            node.child_by_field_name("condition").ok_or(())?,
        )?;
        Ok(Some(head))
    }

    fn bind(&mut self, id: usize, target: Node) -> Result<(), ()> {
        let mut pending = vec![target];
        while let Some(n) = pending.pop() {
            match n.kind() {
                "identifier" => {
                    let name = text(n, self.source);
                    if self.parameters.contains(name) {
                        continue;
                    }
                    if !self.locals.insert(name)
                        && self.language == Language::Cpp
                    {
                        return Err(());
                    }
                    self.nodes[id].defs.push(name);
                }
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

    fn declare(&mut self, id: usize, decl: Node) -> Result<(), ()> {
        if decl.kind() == "init_declarator" {
            self.bind(id, decl.child_by_field_name("declarator").ok_or(())?)?;
            self.expression(id, decl.child_by_field_name("value").ok_or(())?)
        } else {
            self.bind(id, decl)?;
            // A declaration without an initializer stores no explicit value.
            self.nodes[id].defs.clear();
            Ok(())
        }
    }

    fn expression(&mut self, id: usize, root: Node) -> Result<(), ()> {
        let mut cursor = root.walk();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            let field = |key| node.child_by_field_name(key).ok_or(());
            match node.kind() {
                "lambda"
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
                | "preproc_ifdef" => return Err(()),
                "declaration" => return Err(()),
                "update_expression" => {
                    let arg = field("argument")?;
                    if arg.kind() == "identifier" {
                        self.nodes[id].defs.push(text(arg, self.source));
                    }
                    pending.push(arg);
                }
                "assignment"
                | "augmented_assignment"
                | "assignment_expression" => {
                    let left = field("left")?;
                    let compound = node.kind() == "augmented_assignment"
                        || node
                            .child_by_field_name("operator")
                            .is_some_and(|op| op.kind() != "=");
                    if self.language == Language::Python
                        && !matches!(left.kind(), "attribute" | "subscript")
                    {
                        self.bind(id, left)?;
                    } else if left.kind() == "identifier" {
                        self.nodes[id].defs.push(text(left, self.source));
                    } else {
                        pending.push(left)
                    }
                    if compound && left.kind() == "identifier" {
                        pending.push(left)
                    }
                    pending.push(field("right")?);
                }
                "identifier" => {
                    self.nodes[id].uses.push(text(node, self.source));
                }
                _ if node.named_child_count() == 0 => {}
                _ => {
                    // Filter field labels here to avoid parent lookups.
                    let label = match node.kind() {
                        "attribute" => node.child_by_field_name("attribute"),
                        "keyword_argument" => node.child_by_field_name("name"),
                        _ => None,
                    };
                    pending.extend(node.named_children(&mut cursor).filter(
                        |child| {
                            Some(*child) != label && child.kind() != "comment"
                        },
                    ));
                }
            }
        }
        Ok(())
    }

    fn solve(&self, entry: Option<usize>) -> State {
        let mut predecessors = vec![Vec::new(); self.nodes.len()];
        let mut reachable = vec![false; self.nodes.len()];
        let mut stack: Vec<_> = entry.into_iter().collect();
        let mut queue = VecDeque::new();
        while let Some(i) = stack.pop() {
            if reachable[i] {
                continue;
            }
            reachable[i] = true;
            queue.push_front(i);
            for j in self.nodes[i].successors.into_iter().flatten() {
                predecessors[j].push(i);
                stack.push(j);
            }
        }
        let statements = queue.len();
        let branches = queue.iter().filter(|&&i| self.nodes[i].branch).count();
        let mut live_total = 0;
        let mut branch_total = 0;
        let mut dead_stores = 0;

        // Each bit is an independent variable. Process wide functions in
        // batches to keep scratch space linear in the number of statements.
        let locals: Vec<_> = self.locals.iter().copied().collect();
        let mut facts = vec![LiveSet::default(); self.nodes.len()];
        for batch in locals.chunks(u64::BITS as usize) {
            let bits: HashMap<_, _> = batch
                .iter()
                .enumerate()
                .map(|(bit, &name)| (name, 1u64 << bit))
                .collect();
            let mask = |names: &[&str]| {
                names
                    .iter()
                    .filter_map(|name| bits.get(name))
                    .fold(0, |acc, bit| acc | bit)
            };
            for &i in &queue {
                facts[i] = LiveSet {
                    uses: mask(&self.nodes[i].uses),
                    defs: mask(&self.nodes[i].defs),
                    ..LiveSet::default()
                };
            }
            let mut work = queue.clone();
            let mut queued = reachable.clone();
            while let Some(i) = work.pop_front() {
                queued[i] = false;
                let out = self.nodes[i]
                    .successors
                    .into_iter()
                    .flatten()
                    .fold(0, |set, j| set | facts[j].before);
                let current = &mut facts[i];
                current.after = out;
                let input = current.uses | (out & !current.defs);
                if current.before != input {
                    current.before = input;
                    for &j in &predecessors[i] {
                        if !queued[j] {
                            queued[j] = true;
                            work.push_back(j);
                        }
                    }
                }
            }
            for &i in &queue {
                let set = facts[i];
                live_total += set.after.count_ones() as usize;
                if self.nodes[i].branch {
                    branch_total +=
                        (set.before & set.after).count_ones() as usize;
                }
                dead_stores += (set.defs & !set.after).count_ones() as usize;
            }
        }
        State {
            statements,
            branches,
            dead_stores,
            live_total,
            branch_total,
            live_variable_pressure: ratio(live_total, statements),
            branch_state_pressure: ratio(branch_total, branches),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct LiveSet {
    uses: u64,
    defs: u64,
    before: u64,
    after: u64,
}
