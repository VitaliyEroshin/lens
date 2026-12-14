//! Native snapshot analysis. One analyzer reuses the parsers across files.
pub mod cache;
mod flow;
mod syntax;

use serde::{Deserialize, Serialize};
use std::{borrow::Cow, path::Path};
use tree_sitter::Parser;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    Python,
    Cpp,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "py" => Some(Self::Python),
            "cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" => {
                Some(Self::Cpp)
            }
            _ => None,
        }
    }
}

pub struct Analyzer {
    python: Parser,
    cpp: Parser,
}

impl Default for Analyzer {
    fn default() -> Self {
        let mut python = Parser::new();
        let mut cpp = Parser::new();
        python
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .expect("bundled Python grammar");
        cpp.set_language(&tree_sitter_cpp::LANGUAGE.into())
            .expect("bundled C++ grammar");
        Self { python, cpp }
    }
}

impl Analyzer {
    pub fn analyze(
        &mut self,
        path: &str,
        language: Language,
        source: &str,
    ) -> Result<File, String> {
        let source = normalize(source);
        let tree = self
            .parser(language)
            .parse(source.as_bytes(), None)
            .ok_or_else(|| format!("{path}: parse cancelled"))?;
        syntax::measure(path, language, &source, tree.root_node())
    }

    fn parser(&mut self, language: Language) -> &mut Parser {
        match language {
            Language::Python => &mut self.python,
            Language::Cpp => &mut self.cpp,
        }
    }
}

fn normalize(source: &str) -> Cow<'_, str> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.contains('\r') {
        Cow::Owned(source.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(source)
    }
}

/// Analyze successive versions of a single logical source file.
/// Retains at most the last successfully measured revision.
#[derive(Default)]
pub struct RevisionAnalyzer {
    analyzer: Analyzer,
    previous: Option<(Language, String, tree_sitter::Tree)>,
}

impl RevisionAnalyzer {
    pub fn analyze(
        &mut self,
        path: &str,
        language: Language,
        source: &str,
    ) -> Result<File, String> {
        let source = normalize(source);
        let previous = self
            .previous
            .as_ref()
            .filter(|(lang, _, _)| *lang == language)
            .map(|(_, old, tree)| {
                let mut tree = tree.clone();
                if old != &*source {
                    tree.edit(&revision_edit(old, &source));
                }
                tree
            });
        let tree = self
            .analyzer
            .parser(language)
            .parse(source.as_bytes(), previous.as_ref())
            .ok_or_else(|| format!("{path}: parse cancelled"))?;
        let file = syntax::measure(path, language, &source, tree.root_node())?;
        self.previous = Some((language, source.into_owned(), tree));
        Ok(file)
    }
}

fn revision_edit(old: &str, new: &str) -> tree_sitter::InputEdit {
    fn point(text: &str) -> tree_sitter::Point {
        let row = text.bytes().filter(|&b| b == b'\n').count();
        let column = text
            .rsplit_once('\n')
            .map_or(text.len(), |(_, tail)| tail.len());
        tree_sitter::Point::new(row, column)
    }
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let mut suffix = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix)
        || !new.is_char_boundary(new.len() - suffix)
    {
        suffix -= 1;
    }
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    tree_sitter::InputEdit {
        start_byte: start,
        old_end_byte: old_end,
        new_end_byte: new_end,
        start_position: point(&old[..start]),
        old_end_position: point(&old[..old_end]),
        new_end_position: point(&new[..new_end]),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub loc: usize,
    pub sloc: usize,
    pub exceptions_sloc: usize,
    pub functions: Vec<Function>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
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
    pub state: Option<State>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct State {
    pub statements: usize,
    pub branches: usize,
    pub live_variable_pressure: Option<f64>,
    pub branch_state_pressure: Option<f64>,
    pub dead_stores: usize,
    #[serde(skip)]
    live_total: usize,
    #[serde(skip)]
    branch_total: usize,
}

fn ratio(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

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
    let sloc = files.iter().map(|f| f.sloc).sum();
    let exceptions = files.iter().map(|f| f.exceptions_sloc).sum();
    let functions = files.iter().flat_map(|file| &file.functions);
    let count = functions.clone().count();
    let sum = |field: fn(&Function) -> usize| {
        functions.clone().map(field).sum::<usize>()
    };
    let lines = sum(|f| f.sloc);
    let chars = sum(|f| f.code_chars);
    let signatures = sum(|f| f.signature_chars);
    let mut total_mass = 0.0;
    let mut complex_mass = 0.0;
    for f in functions.clone() {
        let mass = f.cc as f64 * (f.sloc as f64).sqrt();
        total_mass += mass;
        if f.cc > 10 {
            complex_mass += mass;
        }
    }
    let states = functions.clone().filter_map(|f| f.state.as_ref());
    let state_count = states.clone().count();
    let state_sum =
        |field: fn(&State) -> usize| states.clone().map(field).sum::<usize>();
    Summary {
        files: files.len(),
        loc: files.iter().map(|f| f.loc).sum(),
        sloc,
        functions: count,
        mean_function_code_chars: ratio(chars, count),
        mean_function_body_chars: ratio(chars - signatures, count),
        mean_signature_chars: ratio(signatures, count),
        signature_char_share: ratio(signatures, chars),
        exceptions_sloc: exceptions,
        exceptions_verbosity: ratio(exceptions, sloc),
        erosion: (total_mass > 0.0).then(|| complex_mass / total_mass),
        complex_function_share: ratio(sum(|f| usize::from(f.cc > 10)), count),
        decision_density: ratio(sum(|f| f.cc - 1), lines),
        call_density: ratio(sum(|f| f.calls), lines),
        exit_density: ratio(sum(|f| f.exits), lines),
        state_functions: state_count,
        live_variable_pressure: ratio(
            state_sum(|s| s.live_total),
            state_sum(|s| s.statements),
        ),
        branch_state_pressure: ratio(
            state_sum(|s| s.branch_total),
            state_sum(|s| s.branches),
        ),
        dead_stores: (state_count > 0).then(|| state_sum(|s| s.dead_stores)),
    }
}
