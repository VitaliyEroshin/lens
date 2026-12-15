//! Backward may-liveness on the reachable subgraph.
use crate::ir::{
    CfgNode, ControlFlowGraph, File, Function, NodeKind, VarId, functions,
};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};

/// Counts over reachable statements, excluding parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Liveness {
    pub statements: usize,
    pub unreachable_statements: usize,
    pub branches: usize,
    /// Sum of |live_out| over statements.
    pub live_out: usize,
    pub definitions: usize,
    /// Definitions whose value is live on at least one outgoing edge.
    pub live_definitions: usize,
}

pub fn liveness(function: &Function) -> Option<Liveness> {
    let cfg = function.cfg.as_ref()?;
    let graph = Reachable::from_cfg(cfg);
    let mut live = graph.count_nodes(&cfg.nodes);
    let cleanup = cfg.notes.iter().any(|n| n == "finally_paths");
    if cleanup {
        live.unreachable_statements = graph.unreachable_spans(&cfg.nodes);
    }
    // One bit per local. Batching keeps scratch space linear in node count.
    let mut facts = vec![LiveSet::default(); cfg.nodes.len()];
    for start in (0..cfg.locals.len()).step_by(u64::BITS as usize) {
        graph.initialize(&cfg.nodes, start, &mut facts);
        graph.propagate(&cfg.nodes, &mut facts);
        if cleanup {
            graph.count_cleanup(&cfg.nodes, &facts, &mut live);
        } else {
            for &i in &graph.order {
                facts[i].accumulate(&mut live);
            }
        }
    }
    Some(live)
}

pub fn pooled_liveness(files: &[File]) -> Option<Liveness> {
    if files.len() <= 1 {
        return functions(files)
            .filter_map(liveness)
            .reduce(Liveness::merge);
    }
    files
        .par_iter()
        .flat_map_iter(|file| file.functions.iter().filter_map(liveness))
        .reduce_with(Liveness::merge)
}

impl Liveness {
    pub(crate) fn merge(mut self, other: Self) -> Self {
        self.statements += other.statements;
        self.unreachable_statements += other.unreachable_statements;
        self.branches += other.branches;
        self.live_out += other.live_out;
        self.definitions += other.definitions;
        self.live_definitions += other.live_definitions;
        self
    }
}

struct Reachable {
    predecessors: Vec<Vec<usize>>,
    order: VecDeque<usize>,
    visited: Vec<bool>,
}

impl Reachable {
    fn from_cfg(cfg: &ControlFlowGraph) -> Self {
        let mut graph = Reachable::new(cfg.nodes.len());
        cfg.visit_reachable(|i, node| {
            graph.visited[i] = true;
            graph.order.push_front(i);
            for j in node.successors.into_iter().flatten().chain(node.exception)
            {
                graph.predecessors[j].push(i);
            }
        });
        graph
    }

    fn new(size: usize) -> Self {
        Self {
            predecessors: vec![Vec::new(); size],
            order: VecDeque::new(),
            visited: vec![false; size],
        }
    }

    fn count_nodes(&self, nodes: &[CfgNode]) -> Liveness {
        Liveness {
            statements: self.order.len(),
            unreachable_statements: nodes
                .iter()
                .zip(&self.visited)
                .filter(|(node, seen)| node.statement && !**seen)
                .count(),
            branches: self
                .order
                .iter()
                .filter(|&&i| nodes[i].kind == NodeKind::Branch)
                .count(),
            ..Liveness::default()
        }
    }

    // Separate finally paths share the same source statements.
    fn unreachable_spans(&self, nodes: &[CfgNode]) -> usize {
        let mut missing = HashSet::new();
        for n in nodes.iter().filter(|n| n.statement) {
            missing.insert(&n.span);
        }
        for &i in &self.order {
            if nodes[i].statement {
                missing.remove(&nodes[i].span);
            }
        }
        missing.len()
    }

    // Pressure is per node. A store is dead only if all copies are dead.
    fn count_cleanup(
        &self,
        nodes: &[CfgNode],
        facts: &[LiveSet],
        live: &mut Liveness,
    ) {
        let mut stores = HashMap::new();
        for &i in &self.order {
            let f = facts[i];
            live.live_out += f.after.count_ones() as usize;
            if f.defs != 0 {
                let key = (&nodes[i].span, f.defs);
                *stores.entry(key).or_insert(0) |= f.after;
            }
        }
        for ((_, defs), after) in stores {
            live.definitions += defs.count_ones() as usize;
            live.live_definitions += (defs & after).count_ones() as usize;
        }
    }

    fn initialize(
        &self,
        nodes: &[CfgNode],
        start: usize,
        facts: &mut [LiveSet],
    ) {
        for &i in &self.order {
            facts[i] = LiveSet {
                uses: mask(start, &nodes[i].uses),
                defs: mask(start, &nodes[i].defs),
                ..LiveSet::default()
            };
        }
    }

    fn propagate(&self, nodes: &[CfgNode], facts: &mut [LiveSet]) {
        let mut work = self.order.clone();
        let mut queued = self.visited.clone();
        while let Some(i) = work.pop_front() {
            queued[i] = false;
            let out = nodes[i]
                .successors
                .into_iter()
                .flatten()
                .fold(0, |set, j| set | facts[j].before);
            let exceptional = nodes[i].exception.map_or(0, |j| facts[j].before);
            if facts[i].update(out, exceptional) {
                for &j in &self.predecessors[i] {
                    if !queued[j] {
                        queued[j] = true;
                        work.push_back(j);
                    }
                }
            }
        }
    }
}

fn mask(start: usize, ids: &[VarId]) -> u64 {
    let mut bits = 0;
    for &id in ids {
        if (start..start + u64::BITS as usize).contains(&id) {
            bits |= 1 << (id - start);
        }
    }
    bits
}

#[derive(Clone, Copy, Default)]
struct LiveSet {
    uses: u64,
    defs: u64,
    before: u64,
    after: u64,
}

impl LiveSet {
    fn update(&mut self, out: u64, exceptional: u64) -> bool {
        self.after = out;
        let input = self.uses | (out & !self.defs) | exceptional;
        let changed = self.before != input;
        self.before = input;
        changed
    }

    fn accumulate(self, flow: &mut Liveness) {
        flow.live_out += self.after.count_ones() as usize;
        flow.definitions += self.defs.count_ones() as usize;
        flow.live_definitions += (self.defs & self.after).count_ones() as usize;
    }
}
