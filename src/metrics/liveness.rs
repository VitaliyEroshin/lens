//! Backward may-liveness on the reachable subgraph.
use crate::ir::{
    CfgNode, ControlFlowGraph, File, Function, NodeKind, VarId, functions,
};
use rayon::prelude::*;
use std::collections::VecDeque;

/// Counts over reachable statements, excluding parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Liveness {
    pub statements: usize,
    pub branches: usize,
    /// Sum of |live_out| over statements.
    pub live_out: usize,
    /// Sum of |live_in ∩ live_out| over branch tests.
    pub live_across_branches: usize,
    pub definitions: usize,
    /// Definitions whose value is live on at least one outgoing edge.
    pub live_definitions: usize,
}

pub fn liveness(function: &Function) -> Option<Liveness> {
    let cfg = function.cfg.as_ref()?;
    let graph = Reachable::from_cfg(cfg);
    let mut live = graph.count_nodes(&cfg.nodes);
    // One bit per local. Batching keeps scratch space linear in node count.
    let mut facts = vec![LiveSet::default(); cfg.nodes.len()];
    for start in (0..cfg.locals.len()).step_by(u64::BITS as usize) {
        graph.initialize(&cfg.nodes, start, &mut facts);
        graph.propagate(&cfg.nodes, &mut facts);
        for &i in &graph.order {
            facts[i]
                .accumulate(&mut live, cfg.nodes[i].kind == NodeKind::Branch);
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
        self.branches += other.branches;
        self.live_out += other.live_out;
        self.live_across_branches += other.live_across_branches;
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
        let mut stack: Vec<_> = cfg.entry.into_iter().collect();
        while let Some(i) = stack.pop() {
            if graph.visited[i] {
                continue;
            }
            graph.visited[i] = true;
            graph.order.push_front(i);
            for j in cfg.nodes[i].successors.into_iter().flatten() {
                graph.predecessors[j].push(i);
                stack.push(j);
            }
        }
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
            branches: self
                .order
                .iter()
                .filter(|&&i| nodes[i].kind == NodeKind::Branch)
                .count(),
            ..Liveness::default()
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
            if facts[i].update(out) {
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
    fn update(&mut self, out: u64) -> bool {
        self.after = out;
        let input = self.uses | (out & !self.defs);
        let changed = self.before != input;
        self.before = input;
        changed
    }

    fn accumulate(self, flow: &mut Liveness, branch: bool) {
        flow.live_out += self.after.count_ones() as usize;
        if branch {
            flow.live_across_branches +=
                (self.before & self.after).count_ones() as usize;
        }
        flow.definitions += self.defs.count_ones() as usize;
        flow.live_definitions += (self.defs & self.after).count_ones() as usize;
    }
}
