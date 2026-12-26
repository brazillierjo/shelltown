//! `shelltown-hook statusline` run for real (test build: `--home` and `--socket` are accepted only there). The person's own
//! status line is relayed with its output and exit code; nothing else of theirs runs; a payload never makes it fail.
#![cfg(feature = "test-tools")]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn home(name: &str, settings: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mt-hook-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    if let Some(s) = settings {
        std::fs::write(dir.join(".claude/settings.json"), s).unwrap();
    }
    dir
}

fn run(home: &Path, input: &[u8]) -> (String, Option<i32>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_shelltown-hook"))
        .args(["statusline", "--home"])
        .arg(home)
        .args(["--socket", "/nonexistent/hook.sock"])
        .current_dir(home)
        // Never the developer's own settings.
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code(),
    )
}

const PAYLOAD: &[u8] = include_bytes!("../../fixtures/statusline/claude-2.1.292.json");

#[test]
fn the_persons_own_status_line_gets_the_same_input_in_the_same_folder_and_its_output_and_code_pass_through(
) {
    let h = home(
        "own",
        Some(
            r#"{"statusLine": {"type": "command", "command": "printf 'mine %s %s' \"$(basename \"$PWD\")\" \"$(grep -c session_id)\"; exit 3"}}"#,
        ),
    );
    let (out, code) = run(&h, PAYLOAD);
    let folder = h.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(out, format!("mine {folder} 1"));
    assert_eq!(code, Some(3));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn without_a_status_line_of_the_persons_nothing_is_printed_and_nothing_fails() {
    for (name, settings) in [
        ("none", None),
        (
            "other-type",
            Some(r#"{"statusLine": {"type": "static", "command": "echo no"}}"#),
        ),
        ("unreadable", Some("{not json")),
        (
            "ours",
            Some(
                r#"{"statusLine": {"type": "command", "command": "/x/shelltown-hook statusline"}}"#,
            ),
        ),
    ] {
        let h = home(name, settings);
        for input in [PAYLOAD, b"" as &[u8], b"not json", b"{\"session_id\": 4}"] {
            let (out, code) = run(&h, input);
            assert_eq!((out.as_str(), code), ("", Some(0)), "{name}");
        }
        let _ = std::fs::remove_dir_all(&h);
    }
}
