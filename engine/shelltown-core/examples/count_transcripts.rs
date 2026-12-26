//! Runs the tolerant reader over a folder of transcripts, in counting mode: no text is kept or displayed, only counts
//! and type names. Usage: count_transcripts <folder> [--keep-content]
use shelltown_core::transcript::{
    AggConfig, AggState, Aggregator, MessageLookup, ReadOutcome, TailReader, TranscriptEvent,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Nothing;
impl MessageLookup for Nothing {
    fn load(&mut self, _id: &str) -> Option<shelltown_core::protocol::Message> {
        None
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            walk(&path, out);
        } else if meta.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(args.get(1).expect("folder"));
    let keep = args.iter().any(|a| a == "--keep-content");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut totals: BTreeMap<&'static str, u64> = BTreeMap::new();
    let mut bytes = 0u64;
    let mut too_long = 0u64;
    let mut longest = 0u64;
    let started = std::time::Instant::now();
    for path in &files {
        let cfg = AggConfig {
            session_id: "ses_x".into(),
            provider_session: "x".into(),
            keep_content: keep,
            home: String::new(),
            ..AggConfig::default()
        };
        let mut agg = Aggregator::new(cfg, AggState::default());
        let mut store = Nothing;
        let mut tail = TailReader::new(0);
        let Ok(file) = shelltown_core::safeio::open_regular(path) else {
            *totals.entry("files refused").or_default() += 1;
            continue;
        };
        loop {
            let outcome = tail
                .read_some(&file, 1 << 20, &mut |line: &[u8]| {
                    agg.ingest(line, &mut store, 1);
                })
                .unwrap();
            let batch = agg.finish_batch();
            *totals.entry("lines read").or_default() += batch.lines_parsed;
            *totals.entry("lines ignored").or_default() += batch.lines_ignored;
            *totals.entry("lines broken").or_default() += batch.lines_broken;
            *totals.entry("messages produced").or_default() += batch.messages.len() as u64;
            for e in &batch.events {
                let name = match e {
                    TranscriptEvent::TurnStarted { .. } => "turns",
                    TranscriptEvent::ToolOpened(_) => "tools opened",
                    TranscriptEvent::ToolClosed(_) => "tools closed",
                    TranscriptEvent::TurnEnded { .. } => "turn ends",
                    TranscriptEvent::ApiError { .. } => "api errors",
                    TranscriptEvent::Compacted { .. } => "compactions",
                    TranscriptEvent::Interrupted { .. } => "interruptions",
                    _ => "other signals",
                };
                *totals.entry(name).or_default() += 1;
            }
            if outcome != ReadOutcome::More {
                break;
            }
        }
        bytes += tail.stats.bytes_read;
        too_long += tail.stats.lines_too_long;
        longest = longest.max(tail.stats.longest_line);
    }
    let elapsed = started.elapsed().as_secs_f64();
    println!("files {}", files.len());
    println!("bytes {bytes}");
    println!("lines too long {too_long}");
    println!("longest line {longest}");
    for (k, v) in &totals {
        println!("{k} {v}");
    }
    println!(
        "throughput {:.0} MB/s over {:.2} s",
        bytes as f64 / 1e6 / elapsed,
        elapsed
    );
}
