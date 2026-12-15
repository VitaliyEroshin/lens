// Tree-sitter can parse "T x(n);" as a function prototype. Accept direct
// initialization only with evidence that an argument denotes a value.
use super::{Build, Builder, Name, Names, Node, field, named};
use crate::frontend::text;

fn declarator(mut n: Node<'_>) -> Node<'_> {
    while let Some(next) = n.child_by_field_name("declarator") {
        n = next;
    }
    n
}

pub(super) fn parameters<'s>(function: Node, source: &'s str) -> Names<'s> {
    let mut node = function;
    while let Some(next) = node.child_by_field_name("declarator") {
        if let Some(params) = next.child_by_field_name("parameters") {
            return named(params)
                .into_iter()
                .map(declarator)
                .filter(|n| n.kind() == "identifier")
                .map(|n| text(n, source))
                .collect();
        }
        node = next;
    }
    Names::new()
}

impl Builder<'_> {
    pub(super) fn resolve_declarator(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        if node.uses.iter().any(|(arg, _)| {
            matches!(arg.text, "true" | "false" | "nullptr")
                || self.parameters.contains(arg.text)
                || self.locals.visible(*arg)
        }) {
            return;
        }
        for def in node.defs.drain(..) {
            self.locals.discard(def);
        }
        node.uses.clear();
        self.note("ambiguous_declarator");
    }

    pub(super) fn direct_init(&mut self, id: usize, decl: Node) -> Build<()> {
        let target = field(decl, "declarator")?;
        if target.kind() != "identifier" {
            self.note("ambiguous_declarator");
            return Ok(());
        }
        let params = field(decl, "parameters")?;
        let mut args = Vec::new();
        for param in named(params) {
            let Some(ty) = param.child_by_field_name("type") else {
                self.note("ambiguous_declarator");
                return Ok(());
            };
            if ty.kind() != "type_identifier" || param.named_child_count() != 1
            {
                self.note("ambiguous_declarator");
                return Ok(());
            }
            let name = Name::new(ty, self.source);
            args.push((name, ty.start_position().row));
        }
        self.nodes[id].uses.extend(args);
        self.bind(id, target)?;
        self.ambiguous.push(id);
        Ok(())
    }
}

impl Builder<'_> {
    pub(super) fn capture(&mut self, id: usize, n: Node) -> Build<()> {
        let captures = field(n, "captures")?;
        self.note("lambda_capture");
        for cap in named(captures) {
            match cap.kind() {
                "lambda_default_capture" => {
                    self.escape_names(field(n, "body")?)
                }
                "lambda_capture_initializer" => {
                    self.scan_expr(id, field(cap, "right")?)?;
                }
                "identifier"
                    if cap.prev_sibling().is_some_and(|p| p.kind() == "&") =>
                {
                    self.escape_names(cap);
                }
                "identifier" => self.scan_expr(id, cap)?,
                "this" => {}
                _ => self.escape_names(cap),
            }
        }
        Ok(())
    }
}

impl Builder<'_> {
    // Ambiguous tensor writes such as m(i,j)=0 can be parsed as a
    // declaration. Their receiver and indices are reads, not new locals.
    pub(super) fn indexed_write(&mut self, id: usize, node: Node) {
        self.note("indexed_write");
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if matches!(n.kind(), "identifier" | "type_identifier") {
                self.nodes[id]
                    .uses
                    .push((Name::new(n, self.source), n.start_position().row));
            } else {
                stack.extend(named(n));
            }
        }
    }
}
