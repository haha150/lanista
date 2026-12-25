//! Lists the files of the web UI and the documentation, so that they become part of the program.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Relative to this package: with an absolute path, working copies that share a target folder use each other's files
    let api = Path::new("../../lanista-api");
    embed("webui", &api.join("webUI"), "make webui");
    embed(
        "docs",
        &api.join("docs"),
        "yarn build in docs/ (see release.yml)",
    );
}

/// Writes `NAME_files.rs`: a sorted list of names and contents, or nothing when the feature is off.
fn embed(name: &str, directory: &Path, how: &str) {
    let mut code = String::from("&[\n");
    if env::var_os(format!("CARGO_FEATURE_EMBED_{}", name.to_uppercase())).is_some() {
        let mut files = Vec::new();
        list(directory, directory, &mut files);
        assert!(
            files.iter().any(|(name, _)| name == "index.html"),
            "\n\nThe feature embed-{name} needs the files in {}. Make them first: {how}\n",
            directory.display()
        );
        files.sort();
        for (name, path) in files {
            writeln!(code, "({name:?}, include_bytes!({path:?})),").unwrap();
        }
    }
    code.push(']');
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join(format!("{name}_files.rs"));
    fs::write(out, code).unwrap();
}

fn list(root: &Path, directory: &Path, files: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", directory.display());
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            list(root, &path, files);
        } else {
            println!("cargo:rerun-if-changed={}", path.display());
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            files.push((name.to_owned(), fs::canonicalize(&path).unwrap()));
        }
    }
}
