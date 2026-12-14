//! Assemble the public JSON schema from IR facts and metric values.
use crate::{
    ir::{File, Function},
    metrics::*,
};
use rayon::prelude::*;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Summary {
    pub files: usize,
    pub loc: usize,
    pub sloc: usize,
    pub functions: usize,
    pub mean_function_code_chars: Option<f64>,
    pub mean_function_body_chars: Option<f64>,
    pub mean_signature_chars: Option<f64>,
    pub signature_char_share: Option<f64>,
    pub exceptions_sloc: usize,
    pub exceptions_verbosity: Option<f64>,
    pub erosion: Option<f64>,
    pub complex_function_share: Option<f64>,
    pub decision_density: Option<f64>,
    pub call_density: Option<f64>,
    pub exit_density: Option<f64>,
    pub state_functions: usize,
    pub live_variable_pressure: Option<f64>,
    pub branch_state_pressure: Option<f64>,
    pub dead_stores: Option<usize>,
}

pub fn summarize(files: &[File]) -> Summary {
    summary_with_liveness(files, pooled_liveness(files))
}

fn summary_with_liveness(files: &[File], flow: Option<Liveness>) -> Summary {
    Summary {
        files: files.len(),
        loc: loc(files),
        sloc: sloc(files),
        functions: function_count(files),
        mean_function_code_chars: mean_function_code_chars(files),
        mean_function_body_chars: mean_function_body_chars(files),
        mean_signature_chars: mean_signature_chars(files),
        signature_char_share: signature_char_share(files),
        exceptions_sloc: exceptions_sloc(files),
        exceptions_verbosity: exceptions_verbosity(files),
        erosion: erosion(files),
        complex_function_share: complex_function_share(files),
        decision_density: decision_density(files),
        call_density: call_density(files),
        exit_density: exit_density(files),
        state_functions: state_functions(files),
        live_variable_pressure: flow.as_ref().and_then(live_variable_pressure),
        branch_state_pressure: flow.as_ref().and_then(branch_state_pressure),
        dead_stores: flow.as_ref().map(dead_stores),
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
        Self {
            summary: summary_with_liveness(files, live),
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
    pub functions: Vec<FunctionReport<'a>>,
}

impl<'a> From<&'a File> for FileReport<'a> {
    fn from(file: &'a File) -> Self {
        Self {
            path: &file.path,
            loc: file.loc,
            sloc: file.sloc,
            exceptions_sloc: file.exceptions_sloc,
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
        Self {
            name: &f.name,
            start: f.start,
            end: f.end,
            sloc: f.sloc,
            code_chars: code_chars(f),
            signature_chars: f.signature_chars,
            body_chars: f.body_chars,
            cc: cc(f),
            loops: f.loops,
            loop_depth: f.loop_depth,
            calls: f.calls,
            exits: f.exits,
            exceptions_sloc: f.exceptions_sloc,
            state: liveness(f),
        }
    }
}

#[derive(Serialize)]
pub struct FunctionReport<'a> {
    pub name: &'a str,
    pub start: usize,
    pub end: usize,
    pub sloc: usize,
    pub code_chars: usize,
    pub signature_chars: usize,
    pub body_chars: usize,
    pub cc: usize,
    pub loops: usize,
    pub loop_depth: usize,
    pub calls: usize,
    pub exits: usize,
    pub exceptions_sloc: usize,
    #[serde(serialize_with = "serialize_state")]
    pub state: Option<Liveness>,
}

fn serialize_state<S: serde::Serializer>(
    live: &Option<Liveness>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    live.as_ref().map(State::from).serialize(serializer)
}

#[derive(Serialize)]
struct State {
    statements: usize,
    branches: usize,
    live_variable_pressure: Option<f64>,
    branch_state_pressure: Option<f64>,
    dead_stores: usize,
}

impl From<&Liveness> for State {
    fn from(flow: &Liveness) -> Self {
        Self {
            statements: flow.statements,
            branches: flow.branches,
            live_variable_pressure: live_variable_pressure(flow),
            branch_state_pressure: branch_state_pressure(flow),
            dead_stores: dead_stores(flow),
        }
    }
}
