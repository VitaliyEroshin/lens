//! Language-independent facts. All counts are exact, including in the cache.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub loc: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub functions: Vec<Function>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub sloc: usize,
    pub signature_chars: usize,
    pub body_chars: usize,
    pub decisions: usize,
    pub loops: usize,
    pub loop_depth: usize,
    pub calls: usize,
    pub exits: usize,
    pub exceptions_sloc: usize,
    /// None when the function could not be lowered to a supported CFG.
    pub cfg: Option<ControlFlowGraph>,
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
    pub uses: Box<[VarId]>,
    pub defs: Box<[VarId]>,
    /// None denotes no edge. For a conditional, slot 1 enters the body
    /// and slot 0 skips it. A single successor may be in either slot.
    pub successors: [Option<NodeId>; 2],
}

pub fn functions(files: &[File]) -> impl Iterator<Item = &Function> {
    files.iter().flat_map(|file| &file.functions)
}
