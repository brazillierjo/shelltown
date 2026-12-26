//! Measures the transcript reader on synthetic lines: no real content. Budget L4 and L6.
//! Usage: cargo run --release -p shelltown-core --example bench_transcript
use shelltown_core::protocol::Message;
use shelltown_core::transcript::{
    AggConfig, AggState, Aggregator, MessageLookup, ReadOutcome, TailReader,
};
use std::io::Write;
use std::time::Instant;

struct Nothing;
impl MessageLookup for Nothing {
    fn load(&mut self, _id: &str) -> Option<Message> {
        None
    }
}

fn line(bytes: usize, n: usize) -> String {
    let text = "le chat dort sur le clavier ".repeat(bytes / 28 + 1);
    let doc = serde_json::json!({"type": "assistant", "uuid": format!("u{n}"), "timestamp": "2026-11-07T00:00:00.000Z", "message": {"id": format!("m{n}"), "role": "assistant", "model": "claude", "stop_reason": "end_turn", "content": [{"type": "text", "text": &text[..bytes]}]}});
    let mut out = doc.to_string();
    out.push('\n');
    out
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p) as usize]
}

fn main() {
    let dir = std::env::temp_dir().join(format!("mt-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    for size in [1_000usize, 156_000, 1_000_000] {
        let mut times = Vec::new();
        let mut file = std::fs::File::create(&path).unwrap();
        let reader_file = shelltown_core::safeio::open_regular(&path).unwrap();
        let cfg = AggConfig {
            session_id: "ses_x".into(),
            provider_session: "x".into(),
            keep_content: true,
            home: String::new(),
            ..AggConfig::default()
        };
        let mut agg = Aggregator::new(cfg, AggState::default());
        let mut tail = TailReader::new(0);
        let mut lookup = Nothing;
        for n in 0..200 {
            let text = line(size, n);
            file.write_all(text.as_bytes()).unwrap();
            let start = Instant::now();
            loop {
                let outcome = tail
                    .read_some(&reader_file, 1 << 20, &mut |l: &[u8]| {
                        agg.ingest(l, &mut lookup, 1);
                    })
                    .unwrap();
                if outcome != ReadOutcome::More {
                    break;
                }
            }
            let batch = agg.finish_batch();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(batch.lines_broken, 0);
        }
        times.sort_by(f64::total_cmp);
        println!("{{\"bytesPerLine\":{size},\"p50Ms\":{:.3},\"p99Ms\":{:.3},\"maxMs\":{:.3},\"bufferBytes\":{},\"stateBytes\":{}}}", percentile(&times, 0.5), percentile(&times, 0.99), times[times.len() - 1], tail.buffer_capacity(), serde_json::to_string(agg.state()).unwrap().len());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
