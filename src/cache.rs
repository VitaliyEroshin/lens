//! Content-addressed file facts shared across checkpoints.
use crate::{Analyzer, File, Language};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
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
            include_str!("ir.rs"),
            include_str!("frontend/mod.rs"),
            include_str!("frontend/lines.rs"),
            include_str!("frontend/cfg.rs"),
            include_str!("frontend/cfg/dispatch.rs"),
            include_str!("frontend/cfg/python.rs"),
            include_str!("frontend/cfg/cpp.rs"),
            include_str!("frontend/cfg/exceptions.rs"),
            include_str!("frontend/cfg/expressions.rs"),
            include_str!("frontend/cfg/locals.rs"),
            include_str!("frontend/cfg/bindings.rs"),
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
        let key = self.key(language, source);
        let entry = self.directory.join(format!("{key}.lens"));
        if let Some(mut file) = load(&entry, key)? {
            file.path = path.to_owned();
            return Ok(file);
        }
        let file = analyzer.analyze(path, language, source)?;
        self.store(&entry, key, &file)
            .map_err(|e| format!("{}: {e}", entry.display()))?;
        Ok(file)
    }

    fn key(&self, language: Language, source: &str) -> blake3::Hash {
        let mut hash = self.version.clone();
        hash.update(match language {
            Language::Python => b"python\0",
            Language::Rust => b"rust\0",
            Language::Cpp => b"cpp\0",
        });
        hash.update(source.as_bytes());
        hash.finalize()
    }

    fn store(
        &self,
        entry: &Path,
        key: blake3::Hash,
        file: &File,
    ) -> io::Result<()> {
        let payload = serde_json::to_vec(file)?;
        let digest = blake3::keyed_hash(key.as_bytes(), &payload);
        let mut temp = NamedTempFile::new_in(&self.directory)?;
        temp.write_all(digest.as_bytes())?;
        temp.write_all(&payload)?;
        temp.persist(entry)?;
        Ok(())
    }
}

fn load(entry: &Path, key: blake3::Hash) -> Result<Option<File>, String> {
    match fs::read(entry) {
        Ok(bytes) => Ok(decode(&bytes, key)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", entry.display())),
    }
}

fn decode(bytes: &[u8], key: blake3::Hash) -> Option<File> {
    let (digest, payload) = bytes.split_at_checked(32)?;
    if digest != blake3::keyed_hash(key.as_bytes(), payload).as_bytes() {
        return None;
    }
    serde_json::from_slice(payload).ok()
}
