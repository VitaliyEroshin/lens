use std::fs;
use std::path::Path;

fn check(path: &Path) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_type().unwrap().is_symlink() {
                check(&entry.path());
            }
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        let source = fs::read_to_string(path).unwrap();
        for (i, line) in source.lines().enumerate() {
            let width = line.chars().count();
            assert!(
                width <= 80,
                "{}:{}: {width} characters",
                path.display(),
                i + 1
            );
        }
    }
}

#[test]
fn rust_lines_fit_in_80_characters() {
    for name in ["src", "tests", "examples", "benches", "build.rs"] {
        let path = Path::new(name);
        if path.exists() {
            check(path);
        }
    }
}
