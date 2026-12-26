//! The engine against the real `claude` binary, against the fake API of `tools/cc-probe`, in an isolated HOME. No model,
//! no quota, no real file. Skipped if `claude`, `python3` or `node` is missing: saying so beats making it up.
mod common;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn found(tool: &str) -> bool {
    Command::new("/usr/bin/which")
        .arg(tool)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn real_claude_binary_against_the_fake_api() {
    run_script("engine_e2e.py", "banc", 300);
}

/// Sessions Shelltown starts, each one the real interactive `claude` in a pseudo-terminal of the engine: creation, pasted
/// messages, stop, resume, permissions decided on the notch through the hook or answered in the terminal, a question and a
/// trust dialog answered in the terminal, discussions, hostile repositories, meetings, protection, no mailbox, Codex
/// absent. Real `claude` not signed in, fake API. The script signs a copy of
/// this test engine ad hoc with the product's identifier and builds `shelltown-hook` with `test-tools` (the hook refuses any
/// other peer): it needs `cargo` and `codesign`. About 3 minutes.
#[test]
fn engine_driven_sessions_against_the_fake_api() {
    run_script("engine_driven.py", "banc-pilote", 900);
}

fn run_script(script: &str, tag: &str, seconds: u64) {
    for tool in ["claude", "python3", "node"] {
        if !found(tool) {
            eprintln!("bench skipped: {tool} missing");
            return;
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Short path: the hook socket (`run/hook.sock`) must not exceed 104 bytes. Not under `/tmp` or `T/`: decision 0016
    // hides `sdk-cli` sessions from temporary folders, and the bench launches some.
    let work = std::path::Path::new("/var/tmp").join(format!("mt-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let out_path = work.join("sortie.txt");
    // Output goes to a file: a pipe can stay open because of the children of `claude` (see tools/cc-probe/README.md).
    let out = std::fs::File::create(&out_path).unwrap();
    let mut child = Command::new("python3")
        .arg(root.join("tools/cc-probe/tests").join(script))
        .env("PROBE_WORK", &work)
        .env("SHELLTOWN_ENGINE", env!("CARGO_BIN_EXE_shelltown-engine"))
        .stdin(Stdio::null())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > end {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let text = std::fs::read_to_string(&out_path).unwrap_or_default();
    println!("{text}");
    assert!(
        status.is_some_and(|s| s.success()),
        "failure on the real binary:\n{text}"
    );
    assert!(text.contains(", 0 failed"), "{text}");
    let _ = std::fs::remove_dir_all(&work);
}
