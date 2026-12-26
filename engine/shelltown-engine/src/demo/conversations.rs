//! The demo conversations, as data: eleven hand-written runs (Markdown, code, diffs, commands, images drawn by code), every
//! sentence a catalog code `demo.*` in the eight languages. Nothing is taken from a real conversation or a real repository;
//! `messages.rs` builds the messages from them.
use shelltown_core::protocol::NoticeBlockLevel;

/// A content block described as data. Every text field is a catalog code (`demo.*`, resolved by `resolve` in the language of
/// the demo) or, for code and command output shared by all languages, the literal text. The names of files, commands and
/// identifiers inside the code are English in every language.
#[derive(Clone, Copy)]
pub(super) enum B {
    /// Markdown text.
    T(&'static str),
    /// Thinking.
    Th(&'static str),
    /// Code: language, text.
    Code(&'static str, &'static str),
    /// Diff: path, language, first line, lines prefixed by space, plus or minus.
    Diff(&'static str, &'static str, u64, &'static str),
    /// Tool: name, input summary, input blocks, result summary, result blocks, exit code, failure, duration.
    Tool(
        &'static str,
        &'static str,
        &'static [B],
        &'static str,
        &'static [B],
        Option<i64>,
        bool,
        u64,
    ),
    /// Image drawn by code: media id, alt text.
    Img(&'static str, &'static str),
    /// Attached file: name, media id.
    File(&'static str, &'static str),
    /// Notice: severity, text.
    Note(NoticeBlockLevel, &'static str),
}

use B::*;

pub(super) struct DStep {
    pub(super) human: bool,
    pub(super) blocks: &'static [B],
}

pub(super) struct DScenario {
    pub(super) title: &'static str,
    pub(super) steps: &'static [DStep],
}

const fn me(blocks: &'static [B]) -> DStep {
    DStep {
        human: true,
        blocks,
    }
}
const fn ai(blocks: &'static [B]) -> DStep {
    DStep {
        human: false,
        blocks,
    }
}

pub(super) static DEMO_SCENARIOS: [DScenario; 11] = [
    // 0. An intermittent test.
    DScenario {
        title: "demo.s0.title",
        steps: &[
            me(&[T("demo.s0.1")]),
            ai(&[
                Th("demo.s0.2"),
                T("demo.s0.3"),
                Tool("Grep", "useFakeTimers|Date.now", &[Code("", "useFakeTimers|Date.now  src/")], "demo.s0.4", &[Code("", "src/session/session.test.ts:12:  vi.useFakeTimers();\nsrc/session/session.test.ts:31:  expect(Date.now()).toBeGreaterThan(start);\nsrc/session/expiry.test.ts:8:  vi.useFakeTimers();\nsrc/session/store.ts:57:  const now = Date.now();")], Some(0), false, 180),
            ]),
            ai(&[Tool("Read", "src/session/session.test.ts", &[Code("", "src/session/session.test.ts")], "demo.s0.5", &[Code("typescript", "import { describe, it, expect, vi } from 'vitest';\nimport { createSession, isExpired } from './store';\n\nvi.useFakeTimers();\nconst start = Date.now();\n\ndescribe('session', () => {\n  it('expires after 30 minutes', () => {\n    const s = createSession('alice');\n    vi.advanceTimersByTime(31 * 60_000);\n    expect(isExpired(s)).toBe(true);\n  });\n\n  it('stays valid just before', () => {\n    const s = createSession('bob');\n    // the clock already moved forward in the previous test\n    vi.advanceTimersByTime(29 * 60_000);\n    expect(isExpired(s)).toBe(false);\n  });\n});")], Some(0), false, 40)]),
            ai(&[
                T("demo.s0.6"),
                Tool("Bash", "npx vitest run --sequence.shuffle src/session", &[Code("bash", "npx vitest run --sequence.shuffle src/session")], "demo.s0.7", &[Code("", " RUN  v2.1.4 /project\n\n ✓ src/session/expiry.test.ts (4) 11ms\n ❯ src/session/session.test.ts (5) 14ms\n   × session > expires after 30 minutes\n\nAssertionError: expected true to be false\n  - Expected: false\n  + Received: true\n ❯ src/session/session.test.ts:31:34\n\n Test Files  1 failed | 1 passed (2)\n      Tests  1 failed | 8 passed (9)")], Some(1), true, 2100),
            ]),
            ai(&[
                T("demo.s0.8"),
                Tool("Edit", "src/session/session.test.ts", &[Diff("src/session/session.test.ts", "typescript", 1, " import { describe, it, expect, vi } from 'vitest';\n import { createSession, isExpired } from './store';\n \n-vi.useFakeTimers();\n-const start = Date.now();\n-\n describe('session', () => {\n+  beforeEach(() => {\n+    vi.useFakeTimers();\n+    vi.setSystemTime(new Date('2026-01-05T09:00:00Z'));\n+  });\n+\n+  afterEach(() => {\n+    vi.useRealTimers();\n+  });\n+\n   it('expires after 30 minutes', () => {")], "demo.s0.9", &[], None, false, 90),
            ]),
            ai(&[Tool("Bash", "npx vitest run --sequence.shuffle src/session", &[Code("bash", "npx vitest run --sequence.shuffle src/session")], "demo.s0.10", &[Code("", " RUN  v2.1.4 /project\n\n ✓ src/session/expiry.test.ts (4) 12ms\n ✓ src/session/session.test.ts (5) 9ms\n\n Test Files  2 passed (2)\n      Tests  9 passed (9)\n   Start at  09:12:44\n   Duration  611ms")], Some(0), false, 2400)]),
            ai(&[T("demo.s0.11")]),
            me(&[T("demo.s0.12")]),
            ai(&[
                Tool("Write", "src/session/order.test.ts", &[Code("typescript", "import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';\nimport { createSession, isExpired } from './store';\n\n// Safeguard: the result must never depend on the order of the tests.\ndescribe('test independence', () => {\n  beforeEach(() => vi.useFakeTimers());\n  afterEach(() => vi.useRealTimers());\n\n  for (const round of [1, 2, 3]) {\n    it(`fresh session, round ${round}`, () => {\n      const s = createSession('carol');\n      vi.advanceTimersByTime(29 * 60_000);\n      expect(isExpired(s)).toBe(false);\n    });\n  }\n});")], "demo.s0.13", &[], None, false, 60),
                T("demo.s0.14"),
            ]),
            me(&[T("demo.s0.15")]),
            ai(&[
                Tool("Bash", "gh pr create --fill --base main", &[Code("bash", "gh pr create --fill --base main")], "demo.s0.16", &[Code("", "Creating pull request for fix/flaky-session-test into main in acme/widgets\n\nhttps://github.com/acme/widgets/pull/128")], Some(0), false, 1800),
                T("demo.s0.17"),
            ]),
        ],
    },
    // 1. Pagination of a Rust API.
    DScenario {
        title: "demo.s1.title",
        steps: &[
            me(&[T("demo.s1.1")]),
            ai(&[
                T("demo.s1.2"),
                Tool("Read", "src/routes/sessions.rs", &[Code("", "src/routes/sessions.rs")], "demo.s1.3", &[Code("rust", "pub async fn list(State(db): State<Db>) -> Result<Json<Vec<Session>>, ApiError> {\n    let rows = db.sessions().all().await?;\n    Ok(Json(rows))\n}")], Some(0), false, 35),
            ]),
            ai(&[
                T("demo.s1.4"),
                Tool("Edit", "src/routes/sessions.rs", &[Diff("src/routes/sessions.rs", "rust", 1, "+#[derive(Deserialize)]\n+pub struct Page {\n+    limit: Option<u32>,\n+    cursor: Option<String>,\n+}\n+\n-pub async fn list(State(db): State<Db>) -> Result<Json<Vec<Session>>, ApiError> {\n-    let rows = db.sessions().all().await?;\n-    Ok(Json(rows))\n+pub async fn list(State(db): State<Db>, Query(page): Query<Page>) -> Result<Json<Listing>, ApiError> {\n+    let limit = page.limit.unwrap_or(50).clamp(1, 200) as usize;\n+    let after = page.cursor.as_deref().map(decode_cursor).transpose()?;\n+    let mut rows = db.sessions().after(after, limit + 1).await?;\n+    let next = (rows.len() > limit).then(|| encode_cursor(&rows[limit - 1].id));\n+    rows.truncate(limit);\n+    Ok(Json(Listing { rows, next }))\n }")], "demo.s1.5", &[], None, false, 120),
            ]),
            ai(&[
                T("demo.s1.6"),
                Code("rust", "use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};\n\npub fn encode_cursor(id: &Uuid) -> String {\n    B64.encode(id.as_bytes())\n}\n\npub fn decode_cursor(raw: &str) -> Result<Uuid, ApiError> {\n    let bytes = B64.decode(raw).map_err(|_| ApiError::bad_request(\"invalid cursor\"))?;\n    Uuid::from_slice(&bytes).map_err(|_| ApiError::bad_request(\"invalid cursor\"))\n}"),
            ]),
            ai(&[Tool("Bash", "cargo test --package api sessions", &[Code("bash", "cargo test --package api sessions")], "demo.s1.7", &[Code("", "   Compiling api v0.4.0 (/project/crates/api)\nwarning: unused import: `std::collections::HashMap`\n --> crates/api/src/routes/sessions.rs:3:5\n  |\n3 | use std::collections::HashMap;\n  |     ^^^^^^^^^^^^^^^^^^^^^^^^^\n\n    Finished `test` profile [unoptimized + debuginfo] in 6.82s\n     Running unittests src/lib.rs\n\nrunning 6 tests\ntest routes::sessions::first_page_has_next ... ok\ntest routes::sessions::last_page_has_no_next ... ok\ntest routes::sessions::limit_is_clamped ... ok\ntest routes::sessions::garbage_cursor_is_refused ... ok\ntest routes::sessions::no_duplicates_while_inserting ... ok\ntest routes::sessions::empty_table ... ok\n\ntest result: ok. 6 passed; 0 failed; 0 ignored")], Some(0), false, 8100)]),
            ai(&[T("demo.s1.8")]),
            me(&[T("demo.s1.9")]),
            ai(&[
                Tool("Edit", "src/routes/sessions.rs", &[Diff("src/routes/sessions.rs", "rust", 1, " use axum::extract::{Query, State};\n-use std::collections::HashMap;\n use uuid::Uuid;")], "demo.s1.10", &[], None, false, 70),
                T("demo.s1.11"),
            ]),
        ],
    },
    // 2. An architecture explanation.
    DScenario {
        title: "demo.s2.title",
        steps: &[
            me(&[T("demo.s2.1")]),
            ai(&[
                Th("demo.s2.2"),
                T("demo.s2.3"),
            ]),
            me(&[T("demo.s2.4")]),
            ai(&[
                Tool("mcp__docs__search_docs", "permissions hook", &[Code("json", "{\n  \"query\": \"permissions hook\",\n  \"limit\": 3\n}")], "demo.s2.5", &[Code("", "1. Security > Decisions    (docs/security/decisions.md)\n2. Protocol > Hook        (docs/protocol/hook.md)\n3. Security > Threat model (docs/security/threat-model.md)")], Some(0), false, 420),
                T("demo.s2.6"),
            ]),
            me(&[T("demo.s2.7")]),
            ai(&[
                T("demo.s2.8"),
                Code("", "  agent  ──hook──►  native helper  ──►  engine  ◄──►  interface\n    ▲                    │ hardware click     │          │\n    └──── decision ◄─────┘                local database  (display only)"),
            ]),
        ],
    },
    // 3. Data analysis and chart.
    DScenario {
        title: "demo.s3.title",
        steps: &[
            me(&[T("demo.s3.1")]),
            ai(&[
                T("demo.s3.2"),
                Tool("Bash", "head -4 sales.csv && wc -l sales.csv", &[Code("bash", "head -4 sales.csv && wc -l sales.csv")], "demo.s3.3", &[Code("", "week,region,product,amount\n1,north,subscription,4120.50\n1,south,subscription,3890.00\n1,north,addon,610.25\n    1201 sales.csv")], Some(0), false, 60),
            ]),
            ai(&[
                T("demo.s3.4"),
                Tool("Bash", "python3 analyze.py", &[Code("python", "import csv, collections\n\ntotal = collections.defaultdict(float)\nwith open('sales.csv') as f:\n    for row in csv.DictReader(f):\n        total[int(row['week'])] += float(row['amount'])\n\nfor week in sorted(total):\n    print(f'W{week:02d}  {total[week]:>10,.2f}')")], "demo.s3.5", &[Code("", "W01    18,420.75\nW02    19,013.10\nW03    18,877.40\nW04    21,302.00\nW05    22,118.65\nW06    23,540.20\nW07    22,981.30\nW08    24,760.85\nW09    26,034.10\nW10    27,415.55\nW11    31,872.40\nW12    33,120.90")], Some(0), false, 540),
            ]),
            ai(&[
                T("demo.s3.6"),
                Img("med_demo_chart", "demo.s3.7"),
                T("demo.s3.8"),
            ]),
            me(&[T("demo.s3.9")]),
            ai(&[
                Tool("Bash", "python3 week11.py", &[Code("bash", "python3 week11.py")], "demo.s3.10", &[Code("", "region   W10        W11        change\nnorth    8,120.40   9,044.10   +11.4%\nsouth    9,802.15  13,120.60   +33.9%\nwest     9,493.00   9,707.70   +2.3%")], Some(0), false, 380),
                T("demo.s3.11"),
                File("week-11-detail.csv", "med_demo_detail_csv"),
            ]),
        ],
    },
    // 4. A build that is too slow.
    DScenario {
        title: "demo.s4.title",
        steps: &[
            me(&[T("demo.s4.1")]),
            ai(&[
                Th("demo.s4.2"),
                Tool("Bash", "git log --oneline --since=\"5 days ago\" -- package.json tsconfig.json vite.config.ts", &[Code("bash", "git log --oneline --since=\"5 days ago\" -- package.json tsconfig.json vite.config.ts")], "demo.s4.3", &[Code("", "9c1e4a7 Enable source maps in production\n41bd02e Update dependencies\nf03a912 Add the compression plugin")], Some(0), false, 90),
            ]),
            ai(&[
                T("demo.s4.4"),
                Tool("Bash", "hyperfine --runs 3 'npm run build' 'SOURCEMAP=0 npm run build'", &[Code("bash", "hyperfine --runs 3 'npm run build' 'SOURCEMAP=0 npm run build'")], "demo.s4.5", &[Code("", "Benchmark 1: npm run build\n  Time (mean ± σ):     128.412 s ±  3.201 s\n\nBenchmark 2: SOURCEMAP=0 npm run build\n  Time (mean ± σ):      49.870 s ±  0.944 s\n\nSummary\n  SOURCEMAP=0 npm run build ran\n    2.57 ± 0.08 times faster than npm run build")], Some(0), false, 540000),
            ]),
            ai(&[
                Note(NoticeBlockLevel::Info, "demo.s4.6"),
                T("demo.s4.7"),
                Tool("Edit", "vite.config.ts", &[Diff("vite.config.ts", "typescript", 14, " export default defineConfig(({ mode }) => ({\n   build: {\n-    sourcemap: true,\n+    // Full source maps only for the production deploy\n+    sourcemap: mode === 'production' ? 'hidden' : false,\n     target: 'es2022',\n   },\n }));")], "demo.s4.8", &[], None, false, 80),
            ]),
            ai(&[
                Tool("Bash", "npm run build", &[Code("bash", "npm run build")], "demo.s4.9", &[Code("", "vite v6.0.3 building for development...\n✓ 1,284 modules transformed.\ndist/index.html                   0.62 kB\ndist/assets/index-B3kq9sHd.css   41.07 kB │ gzip:  8.41 kB\ndist/assets/index-DwQx2m1P.js   912.30 kB │ gzip: 278.55 kB\n✓ built in 48.12s")], Some(0), false, 49000),
                T("demo.s4.10"),
            ]),
            me(&[T("demo.s4.11")]),
            ai(&[T("demo.s4.12")]),
        ],
    },
    // 5. A failing SQL migration.
    DScenario {
        title: "demo.s5.title",
        steps: &[
            me(&[T("demo.s5.1")]),
            ai(&[
                T("demo.s5.2"),
                Code("sql", "-- 0042_add_label.sql\nALTER TABLE products ADD COLUMN label TEXT;\n\nUPDATE products SET label = name WHERE label IS NULL;\n\nCREATE INDEX idx_products_label ON products (label);"),
            ]),
            ai(&[Tool("Bash", "psql $DATABASE_URL_TEST -f migrations/0042_add_label.sql", &[Code("bash", "psql $DATABASE_URL_TEST -f migrations/0042_add_label.sql")], "demo.s5.3", &[Code("", "ALTER TABLE\npsql:migrations/0042_add_label.sql:4: ERROR:  syntax error at or near \"UPDATE\"\nLINE 1: UPDATE products SET label = name WHERE label IS NULL;\n        ^")], Some(3), true, 310)]),
            ai(&[
                Th("demo.s5.4"),
                Tool("Read", "migrations/0042_add_label.sql", &[Code("", "migrations/0042_add_label.sql")], "demo.s5.5", &[Code("sql", "-- 0042_add_label.sql\nALTER TABLE products ADD COLUMN label TEXT\n\nUPDATE products SET label = name WHERE label IS NULL;\n\nCREATE INDEX idx_products_label ON products (label);")], Some(0), false, 30),
                T("demo.s5.6"),
            ]),
            ai(&[
                Tool("Edit", "migrations/0042_add_label.sql", &[Diff("migrations/0042_add_label.sql", "sql", 1, " -- 0042_add_label.sql\n-ALTER TABLE products ADD COLUMN label TEXT\n+ALTER TABLE products ADD COLUMN label TEXT;\n \n UPDATE products SET label = name WHERE label IS NULL;")], "demo.s5.7", &[], None, false, 60),
                Tool("Bash", "psql $DATABASE_URL_TEST -f migrations/0042_add_label.sql", &[Code("bash", "psql $DATABASE_URL_TEST -f migrations/0042_add_label.sql")], "demo.s5.8", &[Code("", "ALTER TABLE\nUPDATE 18342\nCREATE INDEX")], Some(0), false, 1900),
            ]),
            ai(&[T("demo.s5.9")]),
        ],
    },
    // 6. A code review.
    DScenario {
        title: "demo.s6.title",
        steps: &[
            me(&[T("demo.s6.1")]),
            ai(&[Tool("Read", "auth/login.ts", &[Code("", "auth/login.ts")], "demo.s6.2", &[Code("typescript", "export async function login(email: string, password: string) {\n  const user = await db.users.findByEmail(email);\n  if (!user) throw new Error('Unknown user');\n  if (user.password !== password) throw new Error('Wrong password');\n  const token = Math.random().toString(36).slice(2);\n  await db.tokens.insert({ userId: user.id, token });\n  console.log('login', email, password);\n  return token;\n}")], Some(0), false, 45)]),
            ai(&[
                T("demo.s6.3"),
                Diff("auth/login.ts", "typescript", 1, " export async function login(email: string, password: string) {\n   const user = await db.users.findByEmail(email);\n-  if (!user) throw new Error('Unknown user');\n-  if (user.password !== password) throw new Error('Wrong password');\n-  const token = Math.random().toString(36).slice(2);\n+  const ok = user !== null && (await argon2.verify(user.hash, password));\n+  if (!ok) throw new Error('Invalid credentials');\n+  const token = randomBytes(32).toString('base64url');\n   await db.tokens.insert({ userId: user.id, token });\n-  console.log('login', email, password);\n   return token;\n }"),
            ]),
            me(&[T("demo.s6.4")]),
            ai(&[
                T("demo.s6.5"),
                Code("typescript", "if (user.hash === null && user.password === password) {\n  // legacy account: migrate on the way\n  await db.users.update(user.id, { hash: await argon2.hash(password), password: null });\n}"),
            ]),
        ],
    },
    // 7. A piece of writing, without code.
    DScenario {
        title: "demo.s7.title",
        steps: &[
            me(&[T("demo.s7.1")]),
            ai(&[
                T("demo.s7.2"),
            ]),
            me(&[T("demo.s7.3")]),
            ai(&[T("demo.s7.4")]),
            me(&[T("demo.s7.5")]),
            ai(&[T("demo.s7.6")]),
        ],
    },
    // 8. A CSS rework with a screenshot.
    DScenario {
        title: "demo.s8.title",
        steps: &[
            me(&[T("demo.s8.1")]),
            ai(&[
                T("demo.s8.2"),
                Tool("Grep", "grid-template-columns", &[Code("", "grid-template-columns  src/styles/")], "demo.s8.3", &[Code("", "src/styles/home.css:18:  grid-template-columns: repeat(3, 280px);\nsrc/styles/home.css:44:  grid-template-columns: 1fr 1fr;")], Some(0), false, 70),
            ]),
            ai(&[
                T("demo.s8.4"),
                Tool("Edit", "src/styles/home.css", &[Diff("src/styles/home.css", "css", 15, " .cards {\n   display: grid;\n-  grid-template-columns: repeat(3, 280px);\n-  gap: 24px;\n+  grid-template-columns: repeat(auto-fit, minmax(min(100%, 240px), 1fr));\n+  gap: clamp(12px, 3vw, 24px);\n }")], "demo.s8.5", &[], None, false, 55),
            ]),
            ai(&[
                T("demo.s8.6"),
                Img("med_demo_phone", "demo.s8.7"),
                T("demo.s8.8"),
            ]),
            me(&[T("demo.s8.9")]),
            ai(&[
                Tool("Edit", "src/styles/home.css", &[Diff("src/styles/home.css", "css", 6, " .page {\n-  padding: 64px 48px;\n+  padding: clamp(24px, 6vw, 64px) clamp(16px, 5vw, 48px);\n   max-width: 1100px;\n }")], "demo.s8.10", &[], None, false, 50),
                T("demo.s8.11"),
            ]),
        ],
    },
    // 9. Preparing a release.
    DScenario {
        title: "demo.s9.title",
        steps: &[
            me(&[T("demo.s9.1")]),
            ai(&[Tool("Bash", "git log v1.9.0..HEAD --oneline --no-merges", &[Code("bash", "git log v1.9.0..HEAD --oneline --no-merges")], "demo.s9.2", &[Code("", "e81f0c3 Add full-text search\n7ab42d9 Fix date sort in negative time zones\n3c9d11e New settings page\nb0a7f56 Remove the old /v0 API\n58de3a2 Speed up list loading (x3)\n1f6e8b4 Fix the reader memory leak\nd42c7a0 Translate the interface into Italian\n90b3e15 Update dependencies\n2a8f4c6 Add CSV export\nc7731fd Fix a crash on offline startup\n6e05a9b Document keyboard shortcuts")], Some(0), false, 120)]),
            ai(&[Img("med_demo_skyline", "demo.s9.3"), T("demo.s9.4")]),
            me(&[T("demo.s9.5")]),
            ai(&[
                T("demo.s9.6"),
                Code("diff", "-GET https://api.example.test/v0/sessions\n+GET https://api.example.test/v1/sessions"),
            ]),
        ],
    },
    // 10. Deliverables: a report written twice, figures, a page, images, and a Claude artifact published twice (issue #70; its
    // link is fictional and never opened).
    DScenario {
        title: "demo.s10.title",
        steps: &[
            me(&[T("demo.s10.1")]),
            ai(&[
                T("demo.s10.2"),
                Tool("Write", "reports/q3-summary.md", &[Code("markdown", "demo.s10.3")], "File created successfully at: reports/q3-summary.md", &[], None, false, 80),
            ]),
            ai(&[
                Tool("Write", "reports/q3-figures.csv", &[Code("csv", "demo.s10.4")], "File created successfully at: reports/q3-figures.csv", &[], None, false, 40),
                Tool("Write", "site/presentation.html", &[Code("html", "demo.s10.5")], "File created successfully at: site/presentation.html", &[], None, false, 40),
                Tool("Write", "images/q3-curve.png", &[Code("", "PNG")], "File created successfully at: images/q3-curve.png", &[], None, false, 30),
                Tool("Write", "images/logo.svg", &[Code("xml", "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\"><rect width=\"64\" height=\"64\" rx=\"12\" fill=\"#34a853\"/><path d=\"M16 40l12-16 10 12 10-14\" stroke=\"#fff\" stroke-width=\"5\" fill=\"none\"/></svg>")], "File created successfully at: images/logo.svg", &[], None, false, 30),
                Tool("Artifact", "site/q3-board.html", &[Code("json", "{\n  \"file_path\": \"site/q3-board.html\",\n  \"title\": \"Quarter 3 board\"\n}")], "Published site/q3-board.html at https://claude.ai/artifact/DemoQ3Board2026xAmple (Version 1)", &[], None, false, 60),
                T("demo.s10.6"),
            ]),
            me(&[T("demo.s10.7")]),
            ai(&[
                T("demo.s10.8"),
                Tool("Write", "reports/q3-summary.md", &[Code("markdown", "demo.s10.9")], "The file reports/q3-summary.md has been updated", &[], None, false, 70),
                Tool("Artifact", "https://claude.ai/artifact/DemoQ3Board2026xAmple", &[Code("json", "{\n  \"url\": \"https://claude.ai/artifact/DemoQ3Board2026xAmple\",\n  \"file_path\": \"site/q3-board.html\",\n  \"title\": \"Quarter 3 board, on one page\"\n}")], "Published site/q3-board.html at https://claude.ai/artifact/DemoQ3Board2026xAmple (Version 2)", &[], None, false, 50),
            ]),
        ],
    },
];

/// Simulated replies to messages typed in demo mode: generic enough to follow any question, rich enough
/// (list, table, code) to show the streaming rendering.
pub(super) const DEMO_REPLIES: [&str; 8] = [
    "demo.reply.0",
    "demo.reply.1",
    "demo.reply.2",
    "demo.reply.3",
    "demo.reply.4",
    "demo.reply.5",
    "demo.reply.6",
    "demo.reply.7",
];
