use lens::{Analyzer, Language, cache::Cache, summarize};
use rayon::prelude::*;
use serde::Serialize;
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
            if !matches!(
                entry.file_name().to_str(),
                Some(".git" | ".venv" | "__pycache__" | "target")
            ) {
                collect(&entry.path(), paths)?;
            }
        } else if kind.is_file() && Language::from_path(&entry.path()).is_some()
        {
            paths.push(entry.path());
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct Report {
    summary: lens::Summary,
    files: Vec<lens::File>,
}

fn run(
    path: &Path,
    python_only: bool,
    summary_only: bool,
    cache_dir: Option<PathBuf>,
) -> Result<(), String> {
    let mut paths = Vec::new();
    let base = if path.is_dir() {
        collect(path, &mut paths)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if python_only {
            paths.retain(|p| Language::from_path(p) == Some(Language::Python));
        }
        paths.sort();
        path
    } else {
        if python_only && Language::from_path(path) != Some(Language::Python) {
            return Err(format!("expected Python source: {}", path.display()));
        }
        paths.push(path.to_owned());
        path.parent().unwrap_or(Path::new(""))
    };
    let cache = cache_dir
        .map(Cache::open)
        .transpose()
        .map_err(|e| format!("cache: {e}"))?;
    let analyze = |analyzer: &mut Analyzer, file: &PathBuf| {
        let language = Language::from_path(file)
            .ok_or_else(|| format!("unsupported source: {}", file.display()))?;
        let source = fs::read_to_string(file)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let relative =
            file.strip_prefix(base).unwrap_or(file).to_string_lossy();
        match &cache {
            Some(cache) => {
                cache.analyze(analyzer, &relative, language, &source)
            }
            None => analyzer.analyze(&relative, language, &source),
        }
    };
    let files = if paths.len() <= 1 {
        let mut analyzer = Analyzer::default();
        paths
            .iter()
            .map(|file| analyze(&mut analyzer, file))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        // Preserve sorted order for both output and the first reported error.
        paths
            .par_iter()
            .map_init(Analyzer::default, analyze)
            .collect::<Vec<_>>()
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?
    };
    let summary = summarize(&files);
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    if summary_only {
        serde_json::to_writer_pretty(&mut stdout, &summary)
    } else {
        serde_json::to_writer_pretty(&mut stdout, &Report { summary, files })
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
        let language = Language::from_path(path)
            .ok_or_else(|| format!("unsupported source: {}", path.display()))?;
        let source = fs::read_to_string(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let file =
            analyzer.analyze(&path.to_string_lossy(), language, &source)?;
        let summary = summarize(std::slice::from_ref(&file));
        serde_json::to_writer(
            &mut stdout,
            &Report {
                summary,
                files: vec![file],
            },
        )
        .map_err(|e| e.to_string())?;
        writeln!(stdout)
            .and_then(|_| stdout.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let mut python_only = false;
    let mut summary = false;
    let mut paths = Vec::new();
    let mut sequence = false;
    let mut cache_dir = None;
    const USAGE: &str = concat!(
        "Usage: lens [--summary] [--python-only] [--cache-dir DIR] PATH\n",
        "       lens --checkpoints FILE...\n",
        "Measure a Python or C++ file or directory and print JSON.",
    );
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            Some("--checkpoints") => sequence = true,
            Some("--python-only") => python_only = true,
            Some("--summary") => summary = true,
            Some("--cache-dir") => {
                let Some(dir) = args.next() else {
                    eprintln!("{USAGE}");
                    return ExitCode::from(2);
                };
                cache_dir = Some(PathBuf::from(dir));
            }
            Some(s) if s.starts_with('-') => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    let result = if sequence
        && !python_only
        && !paths.is_empty()
        && !summary
        && cache_dir.is_none()
    {
        checkpoints(&paths)
    } else if !sequence && paths.len() == 1 {
        run(&paths[0], python_only, summary, cache_dir)
    } else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("lens: {message}");
            ExitCode::FAILURE
        }
    }
}
