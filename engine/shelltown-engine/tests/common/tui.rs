//! The fake interactive CLIs of the bench (`fake_tui.py`): a `claude` and a `codex` that behave like the real TUIs on a
//! pseudo-terminal and log what they were launched with and what was written to them. Needs `python3`.
use super::Bench;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// What the fake `codex debug models` prints: one model Codex lists.
const MODELS: &str = r#"{"models":[{"slug":"gpt-fake","display_name":"GPT Fake","visibility":"list","default_reasoning_level":"low","supported_reasoning_levels":[{"effort":"low"}]}]}"#;

pub struct Tui {
    pub claude_log: PathBuf,
    pub codex_log: PathBuf,
    pub args: Vec<String>,
}

pub fn python() -> String {
    for dir in std::env::var("PATH").unwrap_or_default().split(':') {
        let p = std::path::Path::new(dir).join("python3");
        if p.is_file() {
            return p.to_string_lossy().into_owned();
        }
    }
    panic!("python3 is needed for the hosted-session tests (fake TUI): put it in the PATH");
}

pub fn tui(b: &Bench, extra: &[&str]) -> Tui {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_tui.py");
    let mut args = Vec::new();
    let mut logs = Vec::new();
    for cli in ["claude", "codex"] {
        let bin = b.root.join(format!("fake-{cli}"));
        let log = b.root.join(format!("{cli}.tui.log"));
        // `claude agents` lists nothing; `codex debug models` (read at start-up where `~/.codex` exists) prints the catalog a test
        // wrote in `models.json`, or one model. Neither is a session.
        let catalog = b.root.join("models.json");
        fs::write(
            &bin,
            format!(
                "#!/bin/sh\nif [ \"$1\" = agents ]; then echo '[]'; exit 0; fi\nif [ \"$1\" = debug ] && [ \"$2\" = models ]; then if [ -f '{}' ]; then cat '{}'; else echo '{MODELS}'; fi; exit 0; fi\nFAKE_CLI={cli} FAKE_LOG='{}' exec '{}' '{}' \"$@\"\n",
                catalog.display(),
                catalog.display(),
                log.display(),
                python(),
                script.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&bin, PermissionsExt::from_mode(0o755)).unwrap();
        args.push(format!("--{cli}-bin"));
        args.push(bin.to_string_lossy().into_owned());
        logs.push(log);
    }
    for a in ["--agents-every-ms", "60000", "--archive-after-ms", "100000"] {
        args.push(a.to_string());
    }
    args.extend(extra.iter().map(std::string::ToString::to_string));
    Tui {
        claude_log: logs.remove(0),
        codex_log: logs.remove(0),
        args,
    }
}

impl Tui {
    pub fn args(&self) -> Vec<&str> {
        self.args.iter().map(String::as_str).collect()
    }
}

pub fn events(log: &PathBuf) -> Vec<Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Waits (up to 15 s) until `pred` holds over the log, and returns it.
pub fn wait_log(log: &PathBuf, what: &str, pred: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let e = events(log);
        if pred(&e) {
            return e;
        }
        if Instant::now() > end {
            panic!("not seen: {what}\n{e:#?}");
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

pub fn of_kind<'a>(e: &'a [Value], kind: &str) -> Vec<&'a Value> {
    e.iter().filter(|v| v["kind"] == kind).collect()
}

pub fn pastes(e: &[Value]) -> Vec<String> {
    of_kind(e, "paste")
        .iter()
        .map(|v| v["text"].as_str().unwrap().to_string())
        .collect()
}

pub fn argv_of(start: &Value) -> Vec<String> {
    start["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect()
}

pub fn has_pair(argv: &[String], flag: &str, value: &str) -> bool {
    argv.windows(2).any(|w| w[0] == flag && w[1] == value)
}

/// The value that follows `flag` in a command line.
pub fn flag_value(argv: &[String], flag: &str) -> String {
    match argv.windows(2).find(|w| w[0] == flag) {
        Some(w) => w[1].clone(),
        None => panic!("{flag} missing: {argv:?}"),
    }
}

/// The settings file Shelltown gave a `claude` launch (`--settings`), read.
pub fn settings_of(argv: &[String]) -> Value {
    serde_json::from_slice(&fs::read(flag_value(argv, "--settings")).unwrap()).unwrap()
}
