//! Content-addressed file reports shared across checkpoints.
use crate::{Analyzer, File, Language};
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use tempfile::NamedTempFile;

pub struct Cache {
    directory: PathBuf,
    version: blake3::Hasher,
}

impl Cache {
    pub fn open(directory: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        // Local builds may change semantics without changing the crate version.
        let mut version = blake3::Hasher::new();
        for input in [
            include_str!("../Cargo.lock"),
            include_str!("lib.rs"),
            include_str!("syntax.rs"),
            include_str!("flow.rs"),
            include_str!("cache.rs"),
        ] {
            version.update(input.as_bytes());
        }
        Ok(Self { directory, version })
    }

    pub fn analyze(
        &self,
        analyzer: &mut Analyzer,
        path: &str,
        language: Language,
        source: &str,
    ) -> Result<File, String> {
        let mut hash = self.version.clone();
        hash.update(match language {
            Language::Python => b"python\0",
            Language::Cpp => b"cpp\0",
        });
        hash.update(source.as_bytes());
        let key = hash.finalize();
        let entry = self.directory.join(format!("{key}.lens"));
        match fs::read(&entry) {
            Ok(bytes) => {
                if let Some(mut file) = decode(&bytes, key) {
                    file.path = path.to_owned();
                    return Ok(file);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", entry.display())),
        }
        let file = analyzer.analyze(path, language, source)?;
        // Aggregation needs exact counts omitted from public JSON.
        let totals: Vec<_> = file
            .functions
            .iter()
            .filter_map(|f| f.state.as_ref())
            .map(|s| (s.live_total, s.branch_total))
            .collect();
        let payload =
            serde_json::to_vec(&(&file, totals)).map_err(|e| e.to_string())?;
        let write = || -> io::Result<()> {
            let mut temp = NamedTempFile::new_in(&self.directory)?;
            temp.write_all(
                blake3::keyed_hash(key.as_bytes(), &payload).as_bytes(),
            )?;
            temp.write_all(&payload)?;
            temp.persist(&entry)?;
            Ok(())
        };
        write().map_err(|e| format!("{}: {e}", entry.display()))?;
        Ok(file)
    }
}

fn decode(bytes: &[u8], key: blake3::Hash) -> Option<File> {
    let (digest, payload) = bytes.split_at_checked(32)?;
    if digest != blake3::keyed_hash(key.as_bytes(), payload).as_bytes() {
        return None;
    }
    let (mut file, totals): (File, Vec<(usize, usize)>) =
        serde_json::from_slice(payload).ok()?;
    let mut counts = totals.into_iter();
    for state in file.functions.iter_mut().filter_map(|f| f.state.as_mut()) {
        (state.live_total, state.branch_total) = counts.next()?;
    }
    Some(file)
}
