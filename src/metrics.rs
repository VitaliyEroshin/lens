//! Pure measurements of a function, a flow analysis or a whole snapshot.
use crate::ir::{File, Function, functions};

mod locality;
pub(crate) use locality::UsageSpans;
pub use locality::mean_var_usage_span;

pub mod defects;
pub use defects::{Defects, dead_stores};

mod liveness;
pub use liveness::{Liveness, liveness, pooled_liveness};

fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

pub fn cc(f: &Function) -> usize {
    1 + f.decisions
}

pub fn mean_nesting_depth(f: &Function) -> Option<f64> {
    ratio(f.nesting_sum, f.sloc)
}

pub fn pooled_nesting_depth(files: &[File]) -> Option<f64> {
    let depth = functions(files).map(|f| f.nesting_sum).sum();
    ratio(depth, function_sloc(files))
}

pub fn mean_live_vars(flow: &Liveness) -> Option<f64> {
    ratio(flow.live_out, flow.statements)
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

pub fn exceptions_sloc(files: &[File]) -> usize {
    files.iter().map(|f| f.exceptions_sloc).sum()
}

pub fn exceptions_verbosity(files: &[File]) -> Option<f64> {
    ratio(exceptions_sloc(files), sloc(files))
}

pub fn expression_wrap_sloc(files: &[File]) -> usize {
    files.iter().map(|f| f.expression_wrap_sloc).sum()
}

pub fn expression_wrap_rate(files: &[File]) -> Option<f64> {
    ratio(expression_wrap_sloc(files), sloc(files))
}

pub fn sloc(files: &[File]) -> usize {
    files.iter().map(|file| file.sloc).sum()
}

pub fn mean_body_chars(files: &[File]) -> Option<f64> {
    let chars = functions(files).map(|f| f.body_chars).sum();
    ratio(chars, function_count(files))
}

pub fn linear_function_ratio(files: &[File]) -> Option<f64> {
    let count = functions(files).filter(|f| cc(f) == 1).count();
    ratio(count, function_count(files))
}

pub const CC_THRESHOLD: usize = 10;

/// Sum of CC above the threshold, normalized by file SLOC.
pub fn excess_cc_per_sloc(files: &[File]) -> Option<f64> {
    let excess = functions(files)
        .map(|f| cc(f).saturating_sub(CC_THRESHOLD))
        .sum();
    ratio(excess, sloc(files))
}

// Depth and decision density use only lines owned by named functions.
fn function_sloc(files: &[File]) -> usize {
    functions(files).map(|f| f.sloc).sum()
}

pub fn decisions_per_sloc(files: &[File]) -> Option<f64> {
    let decisions = functions(files).map(|f| f.decisions).sum();
    ratio(decisions, function_sloc(files))
}
