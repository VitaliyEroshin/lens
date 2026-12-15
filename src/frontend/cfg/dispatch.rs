// C++ dispatch edges are separate from sequential case fallthrough.
use super::{Builder, Entry, Node, NodeKind, Targets, field, named};
use crate::frontend::text;

impl Builder<'_> {
    pub(super) fn switch(&mut self, n: Node, t: Targets) -> Entry {
        let condition = field(n, "condition")?;
        let body = field(n, "body")?;
        if body.kind() != "compound_statement" {
            return Err("unstructured_switch");
        }
        let mut tail = Targets {
            on_break: t.next,
            ..t
        };
        let mut fallback = t.next;
        let mut arms = Vec::new();
        for case in named(body).into_iter().rev() {
            if case.kind() != "case_statement" {
                if has_nested_case(case) {
                    return Err("nested_case");
                }
                tail.next = self.lower(case, tail)?;
                continue;
            }
            let value = case.child_by_field_name("value");
            for stmt in named(case).into_iter().rev() {
                if Some(stmt) != value {
                    if has_nested_case(stmt) {
                        return Err("nested_case");
                    }
                    tail.next = self.lower(stmt, tail)?;
                }
            }
            if let Some(key) = value {
                arms.push((key, tail.next));
            } else {
                fallback = tail.next;
            }
        }
        for (key, entry) in arms {
            let test = self.push(key, fallback, NodeKind::Branch);
            self.nodes[test].successors[1] = entry;
            self.nodes[test].exception = None;
            fallback = Some(test);
        }
        let eval = self.push(condition, fallback, NodeKind::Statement);
        Ok(Some(self.condition(eval, condition)?))
    }

    pub(super) fn directive(&mut self, n: Node, t: Targets) -> Entry {
        self.note("conditional_compilation");
        let alt = n.child_by_field_name("alternative");
        let predicate = n
            .child_by_field_name("condition")
            .or_else(|| n.child_by_field_name("name"));
        let mut body = t;
        for child in named(n).into_iter().rev() {
            if Some(child) != alt && Some(child) != predicate {
                body.next = self.lower(child, body)?;
            }
        }
        if n.kind() == "preproc_else" {
            return Ok(body.next);
        }
        let other = match alt {
            Some(a) => self.lower(a, t)?,
            None => t.next,
        };
        let branch = self.push(predicate.unwrap_or(n), other, NodeKind::Branch);
        self.nodes[branch].exception = None;
        self.nodes[branch].successors[1] = body.next;
        Ok(Some(branch))
    }

    pub(super) fn jump(&mut self, n: Node, t: Targets) -> Entry {
        let label = text(field(n, "label")?, self.source);
        if n.kind() == "goto_statement" {
            let id = self.push(n, None, NodeKind::Statement);
            self.nodes[id].exception = None;
            self.jumps.push((id, label));
            return Ok(Some(id));
        }
        let body = *named(n).last().ok_or("missing_label_body")?;
        let entry = self.lower(body, t)?;
        if self.labels.insert(label, entry).is_some() {
            return Err("duplicate_label");
        }
        Ok(entry)
    }
}

impl Builder<'_> {
    pub(super) fn pattern_match(&mut self, n: Node, t: Targets) -> Entry {
        let mut next = t.next;
        for case in named(field(n, "body")?).into_iter().rev() {
            let pattern = *named(case).first().ok_or("missing_pattern")?;
            let mut arm = self.lower(field(case, "consequence")?, t)?;
            if let Some(guard) = case.child_by_field_name("guard") {
                let test = self.push(guard, next, NodeKind::Branch);
                self.scan_expr(test, guard)?;
                self.nodes[test].successors[1] = arm;
                arm = Some(test);
            }
            if text(pattern, self.source) == "_" {
                next = arm;
                continue;
            }
            let bind = self.push(pattern, arm, NodeKind::Statement);
            self.pattern_bindings(bind, pattern)?;
            if pattern.named_child(0).is_some_and(|p| {
                p.kind() == "dotted_name" && p.named_child_count() == 1
            }) {
                next = Some(bind);
                continue;
            }
            let test = self.push(pattern, next, NodeKind::Branch);
            self.nodes[test].successors[1] = Some(bind);
            next = Some(test);
        }
        let subject = field(n, "subject")?;
        let eval = self.push(subject, next, NodeKind::Statement);
        self.scan_expr(eval, subject)?;
        Ok(Some(eval))
    }

    fn pattern_bindings(
        &mut self,
        id: usize,
        pattern: Node,
    ) -> super::Build<()> {
        let mut stack = vec![pattern];
        while let Some(p) = stack.pop() {
            match p.kind() {
                "case_pattern" | "tuple_pattern" | "list_pattern" => {
                    stack.extend(named(p))
                }
                "dotted_name" if p.named_child_count() == 1 => self
                    .bind(id, p.named_child(0).ok_or("missing_identifier")?)?,
                "integer" | "float" | "true" | "false" | "none" | "string" => {}
                _ => return Err("complex_pattern"),
            }
        }
        Ok(())
    }
}

// A label nested in an if or directive needs its own dispatch entry.
fn has_nested_case(n: Node) -> bool {
    let mut stack = vec![n];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "case_statement" => return true,
            "switch_statement" => {}
            _ => stack.extend(named(node)),
        }
    }
    false
}
