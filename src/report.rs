//! Assemble the public JSON schema from IR facts and metric values.
use crate::{
    ir::{File, Function, functions},
    metrics::*,
};
use rayon::prelude::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Summary {
    pub files: usize,
    pub loc: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub expression_wrap_sloc: usize,
    pub exceptions_verbosity: Option<f64>,
    pub expression_wrap_rate: Option<f64>,
    pub functions: usize,
    pub mean_body_chars: Option<f64>,
    pub mean_nesting_depth: Option<f64>,
    pub excess_cc_per_sloc: Option<f64>,
    pub linear_function_ratio: Option<f64>,
    pub decisions_per_sloc: Option<f64>,
    pub state_functions: usize,
    pub mean_live_vars: Option<f64>,
    pub mean_var_usage_span: Option<f64>,
    pub defects: SummaryDefects,
}

#[derive(Debug, Serialize)]
pub struct SummaryDefects {
    pub dead_stores: Option<usize>,
    pub unreachable_statements: Option<usize>,
    pub unreachable_functions: Option<usize>,
}

pub fn summarize(files: &[File]) -> Summary {
    let spans = functions(files).map(UsageSpans::measure).sum();
    assemble(files, pooled_liveness(files), spans)
}

fn assemble(
    files: &[File],
    flow: Option<Liveness>,
    spans: UsageSpans,
) -> Summary {
    Summary {
        files: files.len(),
        loc: loc(files),
        sloc: sloc(files),
        exceptions_sloc: exceptions_sloc(files),
        expression_wrap_sloc: expression_wrap_sloc(files),
        exceptions_verbosity: exceptions_verbosity(files),
        expression_wrap_rate: expression_wrap_rate(files),
        functions: function_count(files),
        mean_body_chars: mean_body_chars(files),
        mean_nesting_depth: pooled_nesting_depth(files),
        excess_cc_per_sloc: excess_cc_per_sloc(files),
        linear_function_ratio: linear_function_ratio(files),
        decisions_per_sloc: decisions_per_sloc(files),
        state_functions: state_functions(files),
        mean_live_vars: flow.as_ref().and_then(mean_live_vars),
        mean_var_usage_span: spans.mean(),
        defects: SummaryDefects {
            dead_stores: flow.as_ref().map(dead_stores),
            unreachable_statements: flow.map(|f| f.unreachable_statements),
            unreachable_functions: None,
        },
    }
}

#[derive(Serialize)]
pub struct Report<'a> {
    pub summary: Summary,
    pub files: Vec<FileReport<'a>>,
}

impl<'a> Report<'a> {
    pub fn new(files: &'a [File]) -> Self {
        let reports: Vec<_> = match files {
            [] => Vec::new(),
            [file] => vec![FileReport::from(file)],
            _ => files.par_iter().map(FileReport::from).collect(),
        };
        let live = reports
            .iter()
            .flat_map(|file| &file.functions)
            .filter_map(|f| f.state)
            .reduce(Liveness::merge);
        let spans = reports
            .iter()
            .flat_map(|file| &file.functions)
            .map(|f| f.spans)
            .sum();
        Self {
            summary: assemble(files, live, spans),
            files: reports,
        }
    }
}

#[derive(Serialize)]
pub struct FileReport<'a> {
    pub path: &'a str,
    pub loc: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub expression_wrap_sloc: usize,
    pub functions: Vec<FunctionReport<'a>>,
}

impl<'a> From<&'a File> for FileReport<'a> {
    fn from(file: &'a File) -> Self {
        Self {
            path: &file.path,
            loc: file.loc,
            sloc: file.sloc,
            exceptions_sloc: file.exceptions_sloc,
            expression_wrap_sloc: file.expression_wrap_sloc,
            functions: file
                .functions
                .iter()
                .map(FunctionReport::from)
                .collect(),
        }
    }
}

impl<'a> From<&'a Function> for FunctionReport<'a> {
    fn from(f: &'a Function) -> Self {
        let state = liveness(f);
        let spans = UsageSpans::measure(f);
        Self {
            name: &f.name,
            start: f.start,
            end: f.end,
            sloc: f.sloc,
            exceptions_sloc: f.exceptions_sloc,
            expression_wrap_sloc: f.expression_wrap_sloc,
            body_chars: f.body_chars,
            cc: cc(f),
            cfg_error: f.cfg_error.as_deref(),
            cfg_notes: f.cfg.as_ref().map_or(&[], |g| g.notes.as_slice()),
            mean_nesting_depth: mean_nesting_depth(f),
            mean_live_vars: state.as_ref().and_then(mean_live_vars),
            mean_var_usage_span: spans.mean(),
            defects: state.as_ref().map(Defects::from),
            spans,
            state,
        }
    }
}

#[derive(Serialize)]
pub struct FunctionReport<'a> {
    pub name: &'a str,
    pub start: usize,
    pub end: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub expression_wrap_sloc: usize,
    pub body_chars: usize,
    pub cc: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cfg_error: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub cfg_notes: &'a [String],
    pub mean_nesting_depth: Option<f64>,
    pub mean_live_vars: Option<f64>,
    pub mean_var_usage_span: Option<f64>,
    pub defects: Option<Defects>,
    #[serde(skip)]
    state: Option<Liveness>,
    #[serde(skip)]
    spans: UsageSpans,
}
