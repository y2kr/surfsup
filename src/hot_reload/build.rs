use super::{ROOT, Snapshot, stamp};
use std::fs::{self, File};
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn sources(root: &Path) -> Snapshot {
    fn visit(dir: &Path, files: &mut Snapshot) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|ty| ty.is_dir()) {
                visit(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Some(s) = stamp(&path)
            {
                files.insert(path, s);
            }
        }
    }
    let mut files = Snapshot::new();
    visit(&root.join("src"), &mut files);
    for name in ["Cargo.toml", "Cargo.lock", "build.rs"] {
        let path = root.join(name);
        if let Some(s) = stamp(&path) {
            files.insert(path, s);
        }
    }
    files
}

pub(super) fn compile() -> io::Result<File> {
    log::info!("Rebuilding surfsup in the background");
    let mut cmd = Command::new(env!("CARGO"));
    cmd.current_dir(ROOT).args([
        "build",
        "--bin",
        "surfsup",
        "--features",
        "hot-reload",
        "--message-format=json-render-diagnostics",
    ]);
    if !cfg!(debug_assertions) {
        cmd.args(["--release", "--config", "profile.release.incremental=true"]);
    }
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let mut executable = None;
    for line in io::BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
    {
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if msg["reason"] == "compiler-artifact"
            && msg["target"]["name"] == "surfsup"
            && let Some(path) = msg["executable"].as_str()
        {
            executable = Some(PathBuf::from(path));
        }
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    // Pin this artifact even if another cargo invocation replaces the output path.
    File::open(executable.ok_or_else(|| io::Error::other("Cargo reported no executable"))?)
}
