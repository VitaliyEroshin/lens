//! Language-independent facts. All counts are exact, including in the cache.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub loc: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub expression_wrap_sloc: usize,
    pub functions: Vec<Function>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub expression_wrap_sloc: usize,
    /// Sum of block depths on the first token of each source line.
    pub nesting_sum: usize,
    /// Names referenced by the body, including callback references.
    pub references: Vec<String>,
    pub body_chars: usize,
    pub decisions: usize,
    pub loops: usize,
    pub calls: usize,
    pub exits: usize,
    /// None when the function could not be lowered to a supported CFG.
    pub cfg: Option<ControlFlowGraph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cfg_error: Option<String>,
}

pub type NodeId = usize;
pub type VarId = usize;

/// Node and variable IDs index the two tables within this function.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ControlFlowGraph {
    /// An empty body has no entry node.
    pub entry: Option<NodeId>,
    pub nodes: Vec<CfgNode>,
    pub locals: Vec<String>,
    /// Additional conservative approximations used during lowering.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
pub enum NodeKind {
    #[default]
    Statement,
    Branch,
    Break,
    Continue,
    Exit,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CfgNode {
    /// Byte offsets in the normalized source (UTF-8, LF, no BOM).
    pub span: std::ops::Range<usize>,
    pub kind: NodeKind,
    /// True only at the entry of a source statement, not helper nodes.
    pub statement: bool,
    pub uses: Box<[VarId]>,
    /// One zero-based function SLOC index per entry in uses.
    pub use_lines: Box<[usize]>,
    pub defs: Box<[VarId]>,
    /// None denotes no edge. For a conditional, slot 1 enters the body
    /// and slot 0 skips it. A single successor may be in either slot.
    pub successors: [Option<NodeId>; 2],
    /// Exceptional transfer before the local definition takes effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exception: Option<NodeId>,
}

pub fn functions(files: &[File]) -> impl Iterator<Item = &Function> {
    files.iter().flat_map(|file| &file.functions)
}

impl ControlFlowGraph {
    pub fn visit_reachable(&self, mut visit: impl FnMut(NodeId, &CfgNode)) {
        let mut visited = vec![false; self.nodes.len()];
        let mut stack: Vec<_> = self.entry.into_iter().collect();
        while let Some(i) = stack.pop() {
            if visited[i] {
                continue;
            }
            visited[i] = true;
            let node = &self.nodes[i];
            visit(i, node);
            stack.extend(node.successors.into_iter().flatten());
            stack.extend(node.exception);
        }
    }
}
