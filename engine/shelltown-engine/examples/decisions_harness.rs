//! Test bench for the `decisions` module: a minimal "engine" that only has the hook socket and the helper channel.
//! Used by the end-to-end scenarios (tools/cc-probe, tests/notch) while the engine is not assembled.
//! Usage: decisions_harness --socket P --notch-fd N [--journal J] [--test-input] [--home H]
//! Commands on standard input: `install HOOK`, `uninstall HOOK`, `status HOOK`, `quit`.
#![allow(dead_code)]
#[path = "../src/decisions.rs"]
mod decisions;
#[path = "../src/hook_install.rs"]
mod hook_install;
#[path = "../../shelltown-hook/src/peer.rs"]
mod peer;
#[path = "../src/strict.rs"]
mod strict;

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let mut cfg = decisions::Config::new(PathBuf::from(get("--socket").expect("--socket")));
    cfg.notch_fd = get("--notch-fd").map(|v| v.parse().expect("fd"));
    cfg.journal = get("--journal").map(PathBuf::from);
    cfg.accept_test_input = args.iter().any(|a| a == "--test-input");
    cfg.on_notice = Arc::new(|n| println!("{{\"notice\":{:?}}}", format!("{n:?}")));
    cfg.on_open_session = Arc::new(|s| println!("{{\"openSession\":{s:?}}}"));
    cfg.on_open_terminal = Arc::new(|s| println!("{{\"openTerminal\":{s:?}}}"));
    cfg.on_observe = Arc::new(|event, payload| {
        // The real engine derives the state; here, `status` of sessions/<pid>.json is simulated by the events.
        println!(
            "{{\"observe\":{:?},\"session\":{:?}}}",
            event,
            payload
                .get("session_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        );
    });
    let home = get("--home").map(PathBuf::from);
    let dec = decisions::Decisions::start(cfg).expect("start");
    println!("{{\"ready\":true}}");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["install" | "uninstall", hook] => {
                let h = home.clone().expect("--home");
                let marker = h.join("marker.json");
                let r = hook_install::change_via_gesture(
                    &dec,
                    &h,
                    hook,
                    parts[0] == "install",
                    Some(&marker),
                    Duration::from_secs(120),
                    &mut |_| {},
                );
                println!("{{\"{}\":{:?}}}", parts[0], format!("{r:?}"));
            }
            ["status", hook] => {
                let h = home.clone().expect("--home");
                println!(
                    "{{\"status\":{:?}}}",
                    format!(
                        "{:?}",
                        hook_install::status(&h, hook, Some(&h.join("marker.json")))
                    )
                );
            }
            ["waiting", uuid, flag] => dec.session_status(uuid, *flag == "1"),
            ["quit"] => break,
            _ => {}
        }
    }
    dec.stop();
}
