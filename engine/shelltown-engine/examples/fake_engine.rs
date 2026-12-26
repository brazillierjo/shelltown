//! Fake engine for attacks on `shelltown-hook`: it speaks the hook protocol, but in a hostile mode.
//! Usage: fake_engine <socket> <mode> [journal]
//! Modes: good (acknowledges, then `allow`), wrong-challenge, wrong-sha, verdict-first, silent, hold (acknowledges, then waits), swap (acknowledges, then `deny` for another requestId)
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

fn field(line: &str, key: &str) -> String {
    let pat = format!("\"{key}\":\"");
    line.find(&pat)
        .map(|i| {
            line[i + pat.len()..]
                .split('"')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (path, mode) = (&args[1], args[2].as_str());
    let journal = args.get(3).cloned();
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).expect("bind");
    println!("ready");
    for stream in listener.incoming().flatten() {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut out = stream;
        let mut line = String::new();
        let n = reader.read_line(&mut line).unwrap_or(0);
        if let Some(j) = &journal {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(j)
                .and_then(|mut f| {
                    writeln!(
                        f,
                        "received {n} bytes: {}",
                        line.chars().take(60).collect::<String>().trim()
                    )
                });
        }
        if n == 0 {
            continue;
        }
        let (rid, chal, sha) = (
            field(&line, "requestId"),
            field(&line, "challenge"),
            field(&line, "inputSha256"),
        );
        let ack = |c: &str, s: &str| {
            format!("{{\"type\":\"hook.ack\",\"requestId\":\"{rid}\",\"challenge\":\"{c}\",\"inputSha256\":\"{s}\",\"permissionId\":\"prm_x\"}}\n")
        };
        let verdict = |r: &str, c: &str, s: &str, d: &str| {
            format!("{{\"type\":\"hook.verdict\",\"requestId\":\"{r}\",\"challenge\":\"{c}\",\"inputSha256\":\"{s}\",\"decision\":\"{d}\"}}\n")
        };
        let zero = "0".repeat(64);
        match mode {
            "good" => {
                let _ = out.write_all(ack(&chal, &sha).as_bytes());
                let _ = out.write_all(verdict(&rid, &chal, &sha, "allow").as_bytes());
            }
            "wrong-challenge" => {
                let _ = out.write_all(ack(&chal, &sha).as_bytes());
                let _ = out.write_all(verdict(&rid, &zero, &sha, "allow").as_bytes());
            }
            "wrong-sha" => {
                let _ = out.write_all(ack(&chal, &sha).as_bytes());
                let _ = out.write_all(verdict(&rid, &chal, &zero, "allow").as_bytes());
            }
            "swap" => {
                let _ = out.write_all(ack(&chal, &sha).as_bytes());
                let _ = out.write_all(verdict("hk-other", &chal, &sha, "allow").as_bytes());
            }
            "verdict-first" => {
                let _ = out.write_all(verdict(&rid, &chal, &sha, "allow").as_bytes());
            }
            "hold" => {
                let _ = out.write_all(ack(&chal, &sha).as_bytes());
                let mut next = String::new();
                while reader.read_line(&mut next).unwrap_or(0) > 0 {
                    if let Some(j) = &journal {
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(j)
                            .and_then(|mut f| writeln!(f, "rest: {}", next.trim()));
                    }
                    next.clear();
                }
            }
            _ => {}
        }
        // Like the real engine: keep the connection open until the hook closes it.
        let _ = out.set_read_timeout(Some(std::time::Duration::from_secs(2)));
        let mut sink = String::new();
        while reader.read_line(&mut sink).unwrap_or(0) > 0 {
            sink.clear();
        }
    }
}
