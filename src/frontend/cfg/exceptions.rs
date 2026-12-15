// Exception edges leave the protected expression before its store commits.
// A handler and the optional else suite run under the outer handler.
use super::{Builder, Entry, Node, NodeKind, Targets, field, named};

impl Builder<'_> {
    pub(super) fn protected(&mut self, node: Node, targets: Targets) -> Entry {
        let outer = self.handler;
        let cleanup = named(node)
            .into_iter()
            .find(|c| c.kind() == "finally_clause");
        let (targets, unwind) = if let Some(clause) = cleanup {
            self.cleanup(*named(clause).last().ok_or("finally_body")?, targets)?
        } else {
            (targets, outer)
        };
        self.handler = unwind;
        let mut dispatch = unwind;
        let mut normal = targets;
        for child in named(node).into_iter().rev() {
            match child.kind() {
                "finally_clause" => {}
                "else_clause" => normal.next = self.lower(child, targets)?,
                "except_clause" | "catch_clause" => {
                    dispatch = self.handler_entry(child, targets, dispatch)?;
                }
                "block" | "compound_statement" => {}
                kind => return Err(kind),
            }
        }
        self.handler = dispatch;
        let entry = self.lower(field(node, "body")?, normal);
        self.handler = outer;
        entry
    }

    fn handler_entry(
        &mut self,
        clause: Node,
        targets: Targets,
        miss: Option<usize>,
    ) -> Entry {
        let (body, filter, alias) = handler_parts(clause)?;
        let mut entry = self.lower(body, targets)?;
        if let Some(name) = alias {
            let assign = self.push(name, entry, NodeKind::Statement);
            self.bind(assign, name)?;
            entry = Some(assign);
        }
        let Some(test) = filter else { return Ok(entry) };
        let check = self.push(test, miss, NodeKind::Branch);
        self.nodes[check].successors[1] = entry;
        if clause.kind() == "except_clause" {
            self.scan_expr(check, test)?;
        }
        Ok(Some(check))
    }
}

type Handler<'t> = (Node<'t>, Option<Node<'t>>, Option<Node<'t>>);

fn handler_parts(n: Node<'_>) -> super::Build<Handler<'_>> {
    if n.kind() == "catch_clause" {
        let body = field(n, "body")?;
        let params = field(n, "parameters")?;
        let ty = named(params).first().copied();
        let alias = ty.and_then(|t| t.child_by_field_name("declarator"));
        return Ok((body, ty, alias));
    }
    if n.child_by_field_name("alias").is_some()
        || n.child(1).is_some_and(|c| c.kind() == "*")
    {
        return Err("except_group");
    }
    let body = *named(n).last().ok_or("except_body")?;
    let Some(value) = n.child_by_field_name("value") else {
        return Ok((body, None, None));
    };
    if value.kind() != "as_pattern" {
        return Ok((body, Some(value), None));
    }
    let alias = field(value, "alias")?
        .named_child(0)
        .ok_or("except_alias")?;
    Ok((body, value.named_child(0), Some(alias)))
}
