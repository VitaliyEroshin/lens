//! Local control flow and snapshot-wide name reachability.
use super::Liveness;
use crate::ir::{File, Function, functions};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Defects {
    pub dead_stores: usize,
    pub unreachable_statements: usize,
}

pub fn dead_stores(flow: &Liveness) -> usize {
    flow.definitions - flow.live_definitions
}

impl From<&Liveness> for Defects {
    fn from(flow: &Liveness) -> Self {
        Self {
            dead_stores: dead_stores(flow),
            unreachable_statements: flow.unreachable_statements,
        }
    }
}

/// Names are conservative edges: overloads and methods may share a name.
/// Only an explicit set of roots makes this a closed-world measurement.
pub fn unreachable_functions(
    files: &[File],
    entries: &[String],
) -> Result<Option<usize>, String> {
    if entries.is_empty() {
        return Ok(None);
    }
    let mut by_name = HashMap::<&str, Vec<usize>>::new();
    let funcs: Vec<_> = functions(files).collect();
    for (i, f) in funcs.iter().enumerate() {
        let short = f.name.rsplit(['.', ':']).next().unwrap();
        by_name.entry(short).or_default().push(i);
    }
    let mut pending = entry_ids(&funcs, entries)?;
    let mut seen = HashSet::new();
    while let Some(i) = pending.pop() {
        if !seen.insert(i) {
            continue;
        }
        for reference in &funcs[i].references {
            if let Some(ids) = by_name.remove(reference.as_str()) {
                pending.extend(ids);
            }
        }
    }
    Ok(Some(funcs.len() - seen.len()))
}

fn entry_ids(
    funcs: &[&Function],
    entries: &[String],
) -> Result<Vec<usize>, String> {
    let mut pending = Vec::new();
    for root in entries {
        let matches = funcs
            .iter()
            .enumerate()
            .filter(|(_, f)| f.name == *root)
            .map(|(i, _)| i);
        let before = pending.len();
        pending.extend(matches);
        if pending.len() == before {
            return Err(format!("unknown entry function: {root}"));
        }
    }
    Ok(pending)
}
