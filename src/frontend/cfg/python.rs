use super::{
    Build, Builder, Entry, Name, Node, NodeKind, Targets, field, named,
};
use crate::frontend::text;

impl Builder<'_> {
    // Cleanup must resume the original transfer. Sharing a single join
    // would let a return reach statements after the protected suite.
    pub(super) fn cleanup(
        &mut self,
        suite: Node,
        t: Targets,
    ) -> Build<(Targets, Option<usize>)> {
        self.note("finally_paths");
        let outer = self.handler;
        let mut routes = std::collections::HashMap::new();
        let mut route = |next| -> Entry {
            if let Some(&entry) = routes.get(&next) {
                return Ok(entry);
            }
            let entry = self.lower(suite, Targets { next, ..t })?;
            routes.insert(next, entry);
            Ok(entry)
        };
        let mut inside = t;
        inside.next = route(t.next)?;
        inside.on_return = route(t.on_return)?;
        if t.on_continue.is_some() {
            inside.on_continue = route(t.on_continue)?;
            inside.on_break = route(t.on_break)?;
        }
        let exception = route(outer)?;
        Ok((inside, exception))
    }

    pub(super) fn with_suite(&mut self, n: Node, t: Targets) -> Entry {
        let clause = named(n)
            .into_iter()
            .find(|c| c.kind() == "with_clause")
            .ok_or("with_clause")?;
        self.note("context_manager");
        let mut inside = t;
        let outer = self.handler;
        let mut entries = Vec::new();
        for item in named(clause) {
            entries.push(self.enter(item)?);
            let exit = self.push(item, self.handler, NodeKind::Branch);
            // __exit__ can suppress an exception.
            self.nodes[exit].successors[1] = inside.next;
            inside = self.exits(item, inside);
            self.handler = Some(exit);
        }
        let mut entry = self.lower(field(n, "body")?, inside)?;
        self.handler = outer;
        for id in entries.into_iter().rev() {
            self.nodes[id].successors[0] = entry;
            entry = Some(id);
        }
        Ok(entry)
    }

    fn exits(&mut self, item: Node, mut t: Targets) -> Targets {
        let mut exit = |next| Some(self.push(item, next, NodeKind::Statement));
        t.next = exit(t.next);
        t.on_return = exit(t.on_return);
        if t.on_continue.is_some() {
            t.on_break = exit(t.on_break);
            t.on_continue = exit(t.on_continue);
        }
        t
    }

    fn enter(&mut self, item: Node) -> Build<usize> {
        let id = self.push(item, None, NodeKind::Statement);
        let value = field(item, "value")?;
        if value.kind() == "as_pattern" {
            let alias = field(value, "alias")?;
            self.bind(id, alias.named_child(0).ok_or("with_alias")?)?;
            self.scan_expr(id, value.named_child(0).ok_or("with_value")?)?;
        } else {
            self.scan_expr(id, value)?;
        }
        Ok(id)
    }

    pub(super) fn nested_function(&mut self, id: usize, n: Node) -> Build<()> {
        self.note("nested_function");
        self.bind(id, field(n, "name")?)?;
        for param in named(field(n, "parameters")?) {
            if let Some(default) = param.child_by_field_name("value") {
                self.scan_expr(id, default)?;
            }
        }
        // Never execute the inner body in the enclosing graph.
        self.escape_names(field(n, "body")?);
        Ok(())
    }

    pub(super) fn escape_names(&mut self, body: Node) {
        let mut stack = vec![body];
        while let Some(node) = stack.pop() {
            if node.kind() == "identifier" {
                self.deferred.insert(text(node, self.source));
            } else {
                stack.extend(named(node));
            }
        }
    }

    pub(super) fn walrus(&mut self, id: usize, n: Node) -> Build<()> {
        let name = field(n, "name")?;
        self.bind(id, name)?;
        // Within a larger expression the assignment can short-circuit.
        let mut parent = n.parent();
        while let Some(p) =
            parent.filter(|p| p.kind() == "parenthesized_expression")
        {
            parent = p.parent();
        }
        if !matches!(
            parent.map(|p| p.kind()),
            Some("if_statement" | "while_statement" | "expression_statement")
        ) {
            self.deferred.insert(Name::new(name, self.source).text);
            self.note("conditional_assignment");
        }
        Ok(())
    }
}
