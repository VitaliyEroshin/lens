//! Native snapshot analysis. One analyzer reuses the parsers across files.
pub mod cache;
mod frontend;

pub mod ir;
pub mod metrics;
pub mod report;

pub use ir::{File, Function};
pub use report::{Summary, summarize};
use std::{borrow::Cow, path::Path};
use tree_sitter::Parser;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    Python,
    Cpp,
    Rust,
}

impl Language {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "rs" => Some(Self::Rust),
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
    rust: Parser,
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
        let mut rust = Parser::new();
        rust.set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("bundled Rust grammar");
        Self { python, cpp, rust }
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
        frontend::extract(path, language, &source, tree.root_node())
    }

    fn parser(&mut self, language: Language) -> &mut Parser {
        match language {
            Language::Python => &mut self.python,
            Language::Cpp => &mut self.cpp,
            Language::Rust => &mut self.rust,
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
        let previous = self.edited_tree(language, &source);
        let tree = self
            .analyzer
            .parser(language)
            .parse(source.as_bytes(), previous.as_ref())
            .ok_or_else(|| format!("{path}: parse cancelled"))?;
        let file =
            frontend::extract(path, language, &source, tree.root_node())?;
        self.previous = Some((language, source.into_owned(), tree));
        Ok(file)
    }

    fn edited_tree(
        &self,
        language: Language,
        source: &str,
    ) -> Option<tree_sitter::Tree> {
        let (lang, old, tree) = self.previous.as_ref()?;
        if *lang != language {
            return None;
        }
        let mut tree = tree.clone();
        if old != source {
            tree.edit(&revision_edit(old, source));
        }
        Some(tree)
    }
}

fn point(text: &str) -> tree_sitter::Point {
    let row = text.bytes().filter(|&b| b == b'\n').count();
    let column = text
        .rsplit_once('\n')
        .map_or(text.len(), |(_, tail)| tail.len());
    tree_sitter::Point::new(row, column)
}

fn common_prefix(old: &str, new: &str) -> usize {
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    start
}

fn common_suffix(old: &str, new: &str) -> usize {
    let mut suffix = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix)
        || !new.is_char_boundary(new.len() - suffix)
    {
        suffix -= 1;
    }
    suffix
}

fn revision_edit(old: &str, new: &str) -> tree_sitter::InputEdit {
    let start = common_prefix(old, new);
    let suffix = common_suffix(&old[start..], &new[start..]);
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
