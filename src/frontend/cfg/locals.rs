// Lowering runs backwards. Match each occurrence to a declaration only
// after all lexical ranges are known.
use super::{Language, Node, VarId};
use crate::frontend::text;
use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) struct Name<'s> {
    pub text: &'s str,
    at: usize,
}

impl<'s> Name<'s> {
    pub fn new(node: Node, source: &'s str) -> Self {
        Self {
            text: text(node, source),
            at: node.start_byte(),
        }
    }
}

struct Scope {
    span: Range<usize>,
    visible: usize,
}

impl From<Range<usize>> for Scope {
    fn from(span: Range<usize>) -> Self {
        Self {
            visible: span.start,
            span,
        }
    }
}

#[derive(Default)]
pub(super) struct Locals<'s> {
    ranges: HashMap<&'s str, Vec<Scope>>,
}

impl<'s> Locals<'s> {
    pub fn declare(
        &mut self,
        node: Node,
        name: &'s str,
        lang: Language,
    ) -> Result<(), &'static str> {
        let ranges = self.ranges.entry(name).or_default();
        if lang == Language::Cpp {
            ranges.push(scope(node)?);
        } else if ranges.is_empty() {
            ranges.push((0..usize::MAX).into());
        } else if lang == Language::Rust {
            return Err("rust_shadowing");
        }
        Ok(())
    }

    pub fn exclude(&mut self, name: &str) -> bool {
        self.ranges.remove(name).is_some()
    }

    pub fn visible(&self, name: Name) -> bool {
        self.ranges.get(name.text).is_some_and(|ranges| {
            ranges
                .iter()
                .any(|r| (r.visible..r.span.end).contains(&name.at))
        })
    }

    pub fn discard(&mut self, name: Name) {
        if let Some(ranges) = self.ranges.get_mut(name.text) {
            ranges.retain(|r| r.span.start != name.at);
        }
    }

    pub fn index(mut self) -> (Vec<String>, Index<'s>) {
        let mut keys: Vec<_> = self.ranges.keys().copied().collect();
        keys.sort_unstable();
        let mut names = Vec::new();
        let mut starts = HashMap::new();
        for key in keys {
            starts.insert(key, names.len());
            let ranges = self.ranges.get_mut(key).unwrap();
            // Same-name C++ declarations in one block can come from
            // alternative preprocessor arms. Keep one ID after the join.
            if ranges.len() > 1 {
                ranges.sort_unstable_by_key(|r| (r.span.end, r.span.start));
                ranges.dedup_by_key(|r| r.span.end);
                ranges.sort_unstable_by_key(|r| r.span.start);
            }
            names.extend(ranges.iter().map(|_| key.to_owned()));
        }
        (
            names,
            Index {
                starts,
                ranges: self.ranges,
            },
        )
    }
}

pub(super) struct Index<'s> {
    starts: HashMap<&'s str, usize>,
    ranges: HashMap<&'s str, Vec<Scope>>,
}

impl Index<'_> {
    pub fn resolve(&self, occurrence: Name) -> Option<VarId> {
        let ranges = self.ranges.get(occurrence.text)?;
        let i = ranges.iter().rposition(|r| {
            r.span.start == occurrence.at
                || (r.visible..r.span.end).contains(&occurrence.at)
        })?;
        Some(self.starts[occurrence.text] + i)
    }
}

fn scope(id: Node) -> Result<Scope, &'static str> {
    let mut node = id;
    while let Some(parent) = node.parent() {
        let end = match parent.kind() {
            "for_range_loop"
                if parent.child_by_field_name("declarator") == Some(node) =>
            {
                // A range variable is not visible in its own range expression.
                let body = super::field(parent, "body")?;
                return Ok(Scope {
                    span: id.start_byte()..parent.end_byte(),
                    visible: body.start_byte(),
                });
            }
            "switch_statement" | "compound_statement" | "catch_clause"
            | "else_clause" => parent.end_byte(),
            "for_statement" | "for_range_loop" | "if_statement"
            | "while_statement" | "do_statement" => {
                if parent.child_by_field_name("consequence") == Some(node) {
                    node.end_byte()
                } else {
                    parent.end_byte()
                }
            }
            _ => {
                node = parent;
                continue;
            }
        };
        return Ok((id.start_byte()..end).into());
    }
    Err("missing_scope")
}
