use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read source directory") {
        let path = entry.expect("read directory entry").path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            files.push(path);
        }
    }
}

fn manifest_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

#[test]
fn domain_does_not_depend_on_genai() {
    let mut files = Vec::new();
    rust_files(&manifest_path("src/domain"), &mut files);

    for file in files {
        let source = std::fs::read_to_string(&file).expect("read domain source");
        assert!(
            !source.contains("genai::"),
            "domain module must not reference genai: {}",
            file.display()
        );
    }
}

#[test]
fn service_does_not_depend_on_genai() {
    let mut files = Vec::new();
    rust_files(&manifest_path("src/service"), &mut files);

    for file in files {
        let source = std::fs::read_to_string(&file).expect("read service source");
        assert!(
            !source.contains("genai::"),
            "service module must not reference genai: {}",
            file.display()
        );
    }
}

#[test]
fn genai_chat_is_confined_to_the_mapping_module() {
    let allowed = manifest_path("src/infrastructure/genai_mapping.rs");
    let mut files = Vec::new();
    rust_files(&manifest_path("src"), &mut files);

    for file in files {
        if file == allowed {
            continue;
        }
        let source = std::fs::read_to_string(&file).expect("read source");
        assert!(
            !source.contains("genai::chat"),
            "genai::chat must only appear in infrastructure/genai_mapping.rs: {}",
            file.display()
        );
    }
}
