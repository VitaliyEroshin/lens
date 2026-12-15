use lens::{Analyzer, File, Language, cache::Cache, report::Report};
use rayon::prelude::*;
use std::io::Write;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

fn collect(path: &Path, paths: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if !ignored(&entry) {
                collect(&entry.path(), paths)?;
            }
        } else if kind.is_file() && Language::from_path(&entry.path()).is_some()
        {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn ignored(entry: &fs::DirEntry) -> bool {
    matches!(
        entry.file_name().to_str(),
        Some(".git" | ".venv" | "__pycache__" | "target")
    )
}

fn sources(
    path: &Path,
    python_only: bool,
) -> Result<(&Path, Vec<PathBuf>), String> {
    if !path.is_dir() {
        if python_only && Language::from_path(path) != Some(Language::Python) {
            return Err(format!("expected Python source: {}", path.display()));
        }
        let base = path.parent().unwrap_or(Path::new(""));
        return Ok((base, vec![path.to_owned()]));
    }
    let mut paths = Vec::new();
    collect(path, &mut paths)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if python_only {
        paths.retain(|p| Language::from_path(p) == Some(Language::Python));
    }
    paths.sort();
    Ok((path, paths))
}

fn read_source(path: &Path) -> Result<(Language, String), String> {
    let language = Language::from_path(path)
        .ok_or_else(|| format!("unsupported source: {}", path.display()))?;
    let source = fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((language, source))
}

fn analyze_file(
    analyzer: &mut Analyzer,
    file: &Path,
    base: &Path,
    cache: Option<&Cache>,
) -> Result<File, String> {
    let (language, source) = read_source(file)?;
    let relative = file.strip_prefix(base).unwrap_or(file).to_string_lossy();
    match cache {
        Some(cache) => cache.analyze(analyzer, &relative, language, &source),
        None => analyzer.analyze(&relative, language, &source),
    }
}

fn analyze_files(
    base: &Path,
    paths: &[PathBuf],
    cache: Option<&Cache>,
) -> Result<Vec<File>, String> {
    let analyze = |analyzer: &mut Analyzer, file: &PathBuf| {
        analyze_file(analyzer, file, base, cache)
    };
    match paths {
        [] => Ok(Vec::new()),
        [file] => Ok(vec![analyze(&mut Analyzer::default(), file)?]),
        // Preserve sorted order for both output and the first reported error.
        _ => paths
            .par_iter()
            .map_init(Analyzer::default, analyze)
            .collect::<Vec<_>>()
            .into_iter()
            .collect(),
    }
}

fn snapshot(path: &Path, options: Options) -> Result<(), String> {
    let (base, paths) = sources(path, options.python_only)?;
    let cache = options
        .cache_dir
        .map(Cache::open)
        .transpose()
        .map_err(|e| format!("cache: {e}"))?;
    let files = analyze_files(base, &paths, cache.as_ref())?;
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let missing = lens::metrics::defects::unreachable_functions(
        &files,
        &options.entries,
    )?;
    if options.summary {
        let mut summary = lens::summarize(&files);
        summary.defects.unreachable_functions = missing;
        serde_json::to_writer_pretty(&mut stdout, &summary)
    } else {
        let mut report = Report::new(&files);
        report.summary.defects.unreachable_functions = missing;
        serde_json::to_writer_pretty(&mut stdout, &report)
    }
    .map_err(|e| e.to_string())?;
    writeln!(stdout)
        .and_then(|_| stdout.flush())
        .map_err(|e| e.to_string())
}

fn checkpoints(paths: &[PathBuf]) -> Result<(), String> {
    let mut analyzer = lens::RevisionAnalyzer::default();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for path in paths {
        let (language, source) = read_source(path)?;
        let file =
            analyzer.analyze(&path.to_string_lossy(), language, &source)?;
        let report = Report::new(std::slice::from_ref(&file));
        serde_json::to_writer(&mut stdout, &report)
            .map_err(|e| e.to_string())?;
        writeln!(stdout)
            .and_then(|_| stdout.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

const USAGE: &str = concat!(
    "Usage: lens [--summary] [--python-only] [--cache-dir DIR] ",
    "[--entry NAME]... PATH\n",
    "       lens --checkpoints FILE...\n",
    "Measure a Python, C++ or Rust file or directory and print JSON.",
);

#[derive(Default)]
struct Options {
    entries: Vec<String>,
    python_only: bool,
    summary: bool,
    cache_dir: Option<PathBuf>,
}

enum Command {
    Help,
    Snapshot(PathBuf, Options),
    Checkpoints(Vec<PathBuf>),
}

fn parse_args() -> Result<Command, ()> {
    let mut options = Options::default();
    let mut paths = Vec::new();
    let mut sequence = false;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("--checkpoints") => sequence = true,
            Some("--python-only") => options.python_only = true,
            Some("--summary") => options.summary = true,
            Some("--entry") => {
                let name =
                    args.next().ok_or(())?.into_string().map_err(|_| ())?;
                options.entries.push(name);
            }
            Some("--cache-dir") => {
                options.cache_dir = Some(args.next().ok_or(())?.into())
            }
            Some(s) if s.starts_with('-') => return Err(()),
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    options.command(paths, sequence)
}

impl Options {
    fn command(
        self,
        mut paths: Vec<PathBuf>,
        sequence: bool,
    ) -> Result<Command, ()> {
        if sequence {
            if self.python_only
                || !self.entries.is_empty()
                || self.summary
                || self.cache_dir.is_some()
                || paths.is_empty()
            {
                return Err(());
            }
            Ok(Command::Checkpoints(paths))
        } else if paths.len() == 1 {
            Ok(Command::Snapshot(paths.remove(0), self))
        } else {
            Err(())
        }
    }
}

fn main() -> ExitCode {
    let result = match parse_args() {
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Snapshot(path, options)) => snapshot(&path, options),
        Ok(Command::Checkpoints(paths)) => checkpoints(&paths),
        Err(()) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(message) = result {
        eprintln!("lens: {message}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
