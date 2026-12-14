use lens::ir::{CfgNode, ControlFlowGraph, File, Function, NodeKind};
use lens::metrics::*;

#[test]
fn file_and_function_densities_have_different_denominators() {
    let files = [File {
        sloc: 20,
        exceptions_sloc: 4,
        functions: vec![
            Function {
                sloc: 4,
                signature_chars: 10,
                body_chars: 30,
                decisions: 9,
                calls: 2,
                ..Function::default()
            },
            Function {
                sloc: 9,
                signature_chars: 20,
                body_chars: 90,
                decisions: 10,
                exits: 3,
                ..Function::default()
            },
        ],
        ..File::default()
    }];
    assert_eq!(exceptions_verbosity(&files), Some(4.0 / 20.0));
    assert_eq!(call_density(&files), Some(2.0 / 13.0));
    assert_eq!(exit_density(&files), Some(3.0 / 13.0));
    assert_eq!(decision_density(&files), Some(19.0 / 13.0));
    assert_eq!(mean_function_code_chars(&files), Some(75.0));
    assert_eq!(mean_function_body_chars(&files), Some(60.0));
    assert_eq!(mean_signature_chars(&files), Some(15.0));
    assert_eq!(signature_char_share(&files), Some(30.0 / 150.0));
    // CC 10 is below the cutoff. Only CC 11 contributes to the numerator.
    assert_eq!(complex_function_share(&files), Some(0.5));
    assert_eq!(erosion(&files), Some(33.0 / (20.0 + 33.0)));
}

fn function(nodes: Vec<CfgNode>) -> Function {
    Function {
        cfg: Some(ControlFlowGraph {
            entry: Some(0),
            nodes,
            locals: vec!["x".into()],
        }),
        ..Function::default()
    }
}

fn define(next: usize) -> CfgNode {
    CfgNode {
        defs: Box::new([0]),
        successors: [Some(next), None],
        ..CfgNode::default()
    }
}

fn read() -> CfgNode {
    CfgNode {
        uses: Box::new([0]),
        ..CfgNode::default()
    }
}

#[test]
fn pressure_pools_reachable_nodes_and_skips_missing_analyses() {
    let branch = CfgNode {
        kind: NodeKind::Branch,
        successors: [Some(2), Some(3)],
        ..CfgNode::default()
    };
    let files = [File {
        functions: vec![
            Function::default(),
            function(vec![define(1), read()]),
            function(vec![define(1), branch, read(), read(), define(3)]),
        ],
        ..File::default()
    }];
    let live = pooled_liveness(&files).unwrap();
    assert_eq!(state_functions(&files), 2);
    assert_eq!(live.statements, 6);
    assert_eq!(live_variable_pressure(&live), Some(0.5));
    assert_eq!(branch_state_pressure(&live), Some(1.0));
    assert_eq!(dead_stores(&live), 0);
}

#[test]
fn liveness_uses_the_current_graph() {
    let mut f = function(vec![define(1), read()]);
    assert_eq!(dead_stores(&liveness(&f).unwrap()), 0);
    f.cfg.as_mut().unwrap().nodes[1].uses = Box::default();
    assert_eq!(dead_stores(&liveness(&f).unwrap()), 1);
}

#[test]
fn undefined_ratios_are_distinct_from_zero() {
    assert!(pooled_liveness(&[]).is_none());
    assert_eq!(branch_state_pressure(&Liveness::default()), None);
    assert_eq!(erosion(&[]), None);
    assert_eq!(signature_char_share(&[]), None);
    assert_eq!(call_density(&[]), None);
    assert_eq!(exceptions_verbosity(&[]), None);
    let files = [File {
        sloc: 1,
        ..File::default()
    }];
    assert_eq!(exceptions_verbosity(&files), Some(0.0));
}
