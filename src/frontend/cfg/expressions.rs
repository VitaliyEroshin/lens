// Comprehension targets and lambda parameters belong to an inner scope.
// Keep the enclosing statement as a single node, with only its free reads.
use super::bindings::{push_operands, unsupported};
use super::{Build, Builder, Name, Names, Node, field, named};
use crate::frontend::text;

fn bind_pattern<'s>(
    target: Node,
    source: &'s str,
    bound: &mut Names<'s>,
) -> Build<()> {
    let mut stack = vec![target];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "identifier" => {
                bound.insert(text(n, source));
            }
            "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "list_splat_pattern"
            | "dictionary_splat_pattern" => stack.extend(named(n)),
            _ => return Err(n.kind()),
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Context {
    scope: usize,
    deferred: bool,
}

type Pending<'t> = Vec<(Node<'t>, Context)>;

fn lambda<'t>(
    node: Node<'t>,
    outer: Context,
    inner: Context,
    pending: &mut Pending<'t>,
) -> Build<Vec<Node<'t>>> {
    let mut targets = Vec::new();
    if let Some(params) = node.child_by_field_name("parameters") {
        for p in named(params) {
            if let Some(default) = p.child_by_field_name("value") {
                pending.push((default, outer));
            }
            targets.push(p.child_by_field_name("name").unwrap_or(p));
        }
    }
    pending.push((field(node, "body")?, inner));
    Ok(targets)
}

fn comprehension<'t>(
    node: Node<'t>,
    outer: Context,
    inner: Context,
    pending: &mut Pending<'t>,
) -> Build<Vec<Node<'t>>> {
    let mut targets = Vec::new();
    for clause in named(node) {
        if clause.kind() == "for_in_clause" {
            // Only the first iterable belongs to the enclosing scope.
            let ctx = if targets.is_empty() { outer } else { inner };
            pending.push((field(clause, "right")?, ctx));
            targets.push(field(clause, "left")?);
        } else {
            pending.push((clause, inner));
        }
    }
    Ok(targets)
}

fn nested(kind: &str) -> bool {
    matches!(
        kind,
        "lambda"
            | "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
    )
}

impl<'s> Builder<'s> {
    pub(super) fn inner_reads(&mut self, id: usize, root: Node) -> Build<()> {
        let mut pending = vec![(root, Context::default())];
        let mut scopes = vec![Names::new()];
        let mut cursor = root.walk();
        let mut children = Vec::new();
        while let Some((n, ctx)) = pending.pop() {
            match n.kind() {
                kind if nested(kind) => {
                    let inner = Context {
                        scope: scopes.len(),
                        deferred: ctx.deferred
                            || matches!(
                                kind,
                                "lambda" | "generator_expression"
                            ),
                    };
                    let targets = if kind == "lambda" {
                        lambda(n, ctx, inner, &mut pending)?
                    } else {
                        comprehension(n, ctx, inner, &mut pending)?
                    };
                    let mut bound = scopes[ctx.scope].clone();
                    for t in targets {
                        bind_pattern(t, self.source, &mut bound)?;
                    }
                    scopes.push(bound);
                }
                "identifier" => self.read_free(id, n, &scopes[ctx.scope], ctx),
                kind if unsupported(kind, self.language) => return Err(kind),
                _ => {
                    push_operands(n, &mut cursor, &mut children);
                    pending
                        .extend(children.drain(..).map(|child| (child, ctx)));
                }
            }
        }
        Ok(())
    }

    fn read_free(&mut self, id: usize, n: Node, bound: &Names, ctx: Context) {
        let name = Name::new(n, self.source);
        if bound.contains(name.text) {
            return;
        }
        if ctx.deferred {
            self.deferred.insert(name.text);
        } else {
            self.nodes[id].uses.push((name, n.start_position().row));
        }
    }
}
