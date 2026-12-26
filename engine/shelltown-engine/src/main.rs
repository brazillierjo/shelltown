//! Shelltown local engine: a single thread, no lock, no network port in the final build.
mod args;
mod capabilities;
mod codex_cli;
mod conn;
mod continuity;
mod decisions;
mod deliverables;
mod demo;
mod demo_rt;
mod desktop_list;
mod engine;
mod envvars;
mod gestures;
mod guard;
mod handback;
mod handover;
mod hook_install;
mod hosted;
mod knowledge;
mod local;
mod login_env;
mod managed;
mod managed_config;
mod mcp;
mod meeting;
mod memory;
mod modes;
mod notices;
mod observe;
mod open_elsewhere;
mod outbox;
#[path = "../../shelltown-hook/src/peer.rs"]
mod peer;
mod pending;
mod persona;
mod projects;
mod pty;
mod pullrequests;
mod quota;
mod rawlog;
mod repo_scan;
mod repo_trust;
mod requests;
mod runs;
mod seal;
mod sessions;
mod settings;
mod setup;
mod shell;
mod spawn;
mod statusline;
mod strict;
mod terminal;
mod terminal_links;
mod turns;
mod util;
mod watcher;
#[cfg(feature = "dev-ws")]
mod ws;

use engine::{Engine, Transport};

fn main() {
    let options = match args::Options::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("shelltown-engine: {message}");
            std::process::exit(2);
        }
    };
    if let Err(message) = args::check_descriptors(&options) {
        eprintln!("shelltown-engine: {message}");
        std::process::exit(2);
    }
    let mut keep = options.client_fds.clone();
    keep.extend(options.notch_fd);
    keep.extend(options.host_fd);
    // Before any opening: no unknown inheritance, no file readable by others.
    args::close_unknown_fds(&keep);
    unsafe { libc::umask(0o077) };
    util::raise_open_file_limit();

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("shelltown-engine: runtime.failed {e}");
            std::process::exit(1);
        }
    };
    let local = tokio::task::LocalSet::new();
    let code = local.block_on(&runtime, async move {
        let client_fds = options.client_fds.clone();
        let notch_fd = options.notch_fd;
        let host_fd = options.host_fd;
        #[cfg(feature = "dev-ws")]
        let ws_options = (
            options.dev_ws,
            options.dev_ws_info.clone(),
            options.dev_ws_origins.clone(),
        );
        let mut engine = match Engine::new(options) {
            Ok(e) => e,
            Err(message) => {
                util::log("engine.failed", &message);
                return 1;
            }
        };
        for fd in client_fds {
            if let Err(message) = engine.add_unix_client(fd, Transport::ClientFd) {
                util::log("client.failed", &message);
                return 1;
            }
        }
        if let Some(fd) = host_fd {
            if let Err(message) = engine.add_unix_client(fd, Transport::Host) {
                util::log("host.failed", &message);
                return 1;
            }
        }
        if let Some(fd) = notch_fd {
            if let Err(message) = engine.add_unix_client(fd, Transport::Notch) {
                util::log("notch.failed", &message);
                return 1;
            }
            attach_decisions(&mut engine, fd);
        }
        // The MCP helper's socket: what an agent may ask through it is decided on the engine's thread (`mcp.rs`).
        mcp::start(&engine);
        #[cfg(feature = "dev-ws")]
        if let (Some(port), info, origins) = ws_options {
            if let Err(message) = ws::start(
                port,
                info,
                origins,
                engine.dev_token.clone(),
                engine.inbound_sender(),
            )
            .await
            {
                util::log("dev_ws.failed", &message);
                return 1;
            }
        }
        engine.run().await
    });
    std::process::exit(code);
}

/// Wires up the decisions module: hook socket, pinned helper fingerprint, writer through the helper connection's queue.
fn attach_decisions(engine: &mut Engine, notch_fd: i32) {
    let socket = engine.o.data_dir.join("run").join("hook.sock");
    if socket.as_os_str().len() >= 104 {
        util::log(
            "decisions.socket_path_too_long",
            "no hook: socket path too long",
        );
        return;
    }
    let mut cfg = decisions::Config::new(socket);
    cfg.notch_fd = Some(notch_fd);
    cfg.routed = true;
    cfg.journal = Some(engine.o.data_dir.join("decisions.jsonl"));
    // Final build: the helper is pinned by cdhash. Test build: no pinning, "test_build" proof accepted.
    cfg.pin_notch = option_env!("SHELLTOWN_PIN_NOTCH_CDHASH")
        .filter(|h| !h.is_empty())
        .map(|hash| {
            let id = option_env!("SHELLTOWN_NOTCH_ID").unwrap_or("app.shelltown.mac.notch");
            format!("identifier \"{id}\" and cdhash H\"{hash}\"")
        });
    cfg.accept_test_input = cfg!(feature = "test-tools");
    let tx = engine.internal_tx.clone();
    // What the decision threads learn goes back to the engine thread: summaries for clients, hook facts.
    let notice_tx = tx.clone();
    cfg.on_notice = std::sync::Arc::new(move |n| {
        let _ = notice_tx.send(engine::Internal::Notice(n));
    });
    let observe_tx = tx.clone();
    cfg.on_observe = std::sync::Arc::new(move |event, payload| {
        let _ = observe_tx.send(engine::Internal::Observe { event, payload });
    });
    let status_tx = tx.clone();
    cfg.on_statusline = std::sync::Arc::new(move |frame| {
        let _ = status_tx.send(engine::Internal::StatusLine(frame));
    });
    // "Open the conversation" and "Terminal" on the notch open the same window: the conversation is the session's terminal.
    let open_tx = tx.clone();
    let open: std::sync::Arc<dyn Fn(String) + Send + Sync> = std::sync::Arc::new(move |sid| {
        let _ = open_tx.send(engine::Internal::OpenSession(sid));
    });
    cfg.on_open_session = open.clone();
    cfg.on_open_terminal = open;
    let decisions = match decisions::Decisions::start(cfg) {
        Ok(d) => std::sync::Arc::new(d),
        Err(e) => return util::log("decisions.failed", &e.to_string()),
    };
    decisions.attach_writer(std::sync::Arc::new(move |bytes: &[u8]| {
        tx.send(engine::Internal::DecisionOut(
            String::from_utf8_lossy(bytes).trim_end().to_string(),
        ))
        .is_ok()
    }));
    engine.notch_conn = engine
        .conns
        .values()
        .find(|c| c.transport == Transport::Notch)
        .map(|c| c.id);
    decisions.set_sound(engine.settings.sound());
    decisions.set_locale(engine.settings.locale());
    decisions.set_notch_screen(engine.settings.notch_screen());
    decisions.set_notch_external(engine.settings.principal_bool("notify.notch", true));
    engine.decisions = Some(decisions);
}
