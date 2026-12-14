//! Pure measurements of a function, a flow analysis or a whole snapshot.
use crate::ir::{File, Function, functions};

mod liveness;
pub use liveness::{Liveness, liveness, pooled_liveness};

fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

pub fn cc(f: &Function) -> usize {
    1 + f.decisions
}

pub fn code_chars(f: &Function) -> usize {
    f.signature_chars + f.body_chars
}

pub fn live_variable_pressure(flow: &Liveness) -> Option<f64> {
    ratio(flow.live_out, flow.statements)
}

pub fn branch_state_pressure(flow: &Liveness) -> Option<f64> {
    ratio(flow.live_across_branches, flow.branches)
}

pub fn dead_stores(flow: &Liveness) -> usize {
    flow.definitions - flow.live_definitions
}

pub fn function_count(files: &[File]) -> usize {
    files.iter().map(|file| file.functions.len()).sum()
}

pub fn state_functions(files: &[File]) -> usize {
    functions(files).filter(|f| f.cfg.is_some()).count()
}

pub fn loc(files: &[File]) -> usize {
    files.iter().map(|file| file.loc).sum()
}

pub fn sloc(files: &[File]) -> usize {
    files.iter().map(|file| file.sloc).sum()
}

pub fn exceptions_sloc(files: &[File]) -> usize {
    files.iter().map(|file| file.exceptions_sloc).sum()
}

pub fn exceptions_verbosity(files: &[File]) -> Option<f64> {
    ratio(exceptions_sloc(files), sloc(files))
}

pub fn mean_function_code_chars(files: &[File]) -> Option<f64> {
    let chars = functions(files).map(code_chars).sum();
    ratio(chars, function_count(files))
}

pub fn mean_function_body_chars(files: &[File]) -> Option<f64> {
    let chars = functions(files).map(|f| f.body_chars).sum();
    ratio(chars, function_count(files))
}

pub fn mean_signature_chars(files: &[File]) -> Option<f64> {
    let chars = functions(files).map(|f| f.signature_chars).sum();
    ratio(chars, function_count(files))
}

pub fn signature_char_share(files: &[File]) -> Option<f64> {
    let signatures = functions(files).map(|f| f.signature_chars).sum();
    ratio(signatures, functions(files).map(code_chars).sum())
}

fn is_complex(f: &Function) -> bool {
    cc(f) > 10
}

pub fn complex_function_share(files: &[File]) -> Option<f64> {
    let complex = functions(files).filter(|f| is_complex(f)).count();
    ratio(complex, function_count(files))
}

/// Share of complexity-weighted mass in complex functions.
pub fn erosion(files: &[File]) -> Option<f64> {
    let mut total = 0.0;
    let mut complex = 0.0;
    for f in functions(files) {
        let mass = cc(f) as f64 * (f.sloc as f64).sqrt();
        total += mass;
        if is_complex(f) {
            complex += mass;
        }
    }
    (total > 0.0).then(|| complex / total)
}

// Densities exclude code outside named functions from both counts.
fn function_sloc(files: &[File]) -> usize {
    functions(files).map(|f| f.sloc).sum()
}

pub fn decision_density(files: &[File]) -> Option<f64> {
    let decisions = functions(files).map(|f| f.decisions).sum();
    ratio(decisions, function_sloc(files))
}

pub fn call_density(files: &[File]) -> Option<f64> {
    let calls = functions(files).map(|f| f.calls).sum();
    ratio(calls, function_sloc(files))
}

pub fn exit_density(files: &[File]) -> Option<f64> {
    let exits = functions(files).map(|f| f.exits).sum();
    ratio(exits, function_sloc(files))
}
