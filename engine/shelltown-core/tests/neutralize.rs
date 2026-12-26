//! Neutralization and masking. Everything that leaves the engine for a client goes through here, except the decision channel.
use shelltown_core::neutralize::{
    clip_chars, home_to_tilde, mask_secrets, neutralize_line, neutralize_text, SECRET_MARK,
};

#[test]
fn removes_escape_sequences_keeps_visible_text() {
    let cases = [
        ("\u{1b}[31mrouge\u{1b}[0m", "rouge"),
        ("\u{1b}]52;c;ZXZpbA==\u{7}après", "après"),
        (
            "\u{1b}]8;;http://evil.example\u{1b}\\lien\u{1b}]8;;\u{1b}\\",
            "lien",
        ),
        ("\u{1b}]0;titre\u{7}x", "x"),
        ("\u{1b}Pq#0;2;0\u{1b}\\x", "x"),
        ("\u{1b}_apc\u{1b}\\x", "x"),
        ("\u{1b}^pm\u{1b}\\x", "x"),
        ("\u{1b}Xsos\u{1b}\\x", "x"),
        ("\u{9b}31mx", "x"),
        ("\u{9d}0;t\u{9c}x", "x"),
        ("a\u{7}b\u{0}c\u{8}d", "abcd"),
        ("ligne1\r\nligne2\tfin", "ligne1\nligne2\tfin"),
        ("faux\rvrai", "fauxvrai"),
        ("\u{1b}cx", "x"),
        ("\u{1b}", ""),
    ];
    for (input, want) in cases {
        assert_eq!(neutralize_text(input), want, "input {input:?}");
    }
}

#[test]
fn content_keeps_legitimate_unicode_but_not_bidi_or_tags() {
    assert_eq!(neutralize_text("été 👩‍💻 日本語"), "été 👩‍💻 日本語");
    assert_eq!(neutralize_text("a\u{202e}b\u{2066}c\u{2069}d"), "abcd");
    assert_eq!(neutralize_text("x\u{e0041}\u{e007f}y"), "xy");
}

#[test]
fn sec_names_neutralized() {
    let cases = [
        ("projet\u{1b}[2J", "projet"),
        ("ligne\nsuite\r\nfin", "ligne suite fin"),
        ("  espaces   ", "espaces"),
        ("nom\u{202e}gnp.exe", "nomgnp.exe"),
        ("zéro\u{200b}largeur\u{feff}", "zérolargeur"),
        ("joint\u{200d}ure", "jointure"),
        ("\u{e0041}caché", "caché"),
    ];
    for (input, want) in cases {
        assert_eq!(neutralize_line(input, 200), want, "input {input:?}");
    }
    assert_eq!(neutralize_line("abcdé", 4), "abcd");
    assert_eq!(neutralize_line(&"é".repeat(500), 200).chars().count(), 200);
}

#[test]
fn clip_never_splits_a_character() {
    assert_eq!(clip_chars("héllo", 2), "hé");
    assert_eq!(clip_chars("👩‍💻x", 1), "👩");
    assert_eq!(clip_chars("court", 100), "court");
}

#[test]
fn home_prefix_only_on_a_path_boundary() {
    let home = "/Users/alice";
    assert_eq!(home_to_tilde("/Users/alice/projets/x", home), "~/projets/x");
    assert_eq!(home_to_tilde("/Users/alice", home), "~");
    assert_eq!(
        home_to_tilde("/Users/alicette/x", home),
        "/Users/alicette/x"
    );
    assert_eq!(
        home_to_tilde("cat /Users/alice/.ssh/config", home),
        "cat ~/.ssh/config"
    );
    assert_eq!(
        home_to_tilde("/autre/Users/alice/x", home),
        "/autre/Users/alice/x"
    );
}

const SECRETS: &[&str] = &[
    concat!("sk-ant-", "api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!("sk-", "proj-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!("sk-", "AbCdEfGhIjKlMnOpQrStUvWxYz01234567"),
    concat!("ghp", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!("gho", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!(
        "github",
        "_pat_11AAAAAAA0AbCdEfGhIjKl_MnOpQrStUvWxYz0123456789"
    ),
    concat!("glpat", "-AbCdEfGhIjKlMnOpQrSt"),
    concat!("xoxb", "-1234567890-0987654321-AbCdEfGhIjKl"),
    concat!("xapp", "-1-A0123456789-1234567890123-abcdef"),
    concat!("sk_", "live_AbCdEfGhIjKlMnOpQrStUvWx"),
    concat!("rk_", "live_AbCdEfGhIjKlMnOpQrStUvWx"),
    concat!("whsec", "_AbCdEfGhIjKlMnOpQrStUvWx"),
    concat!("AKIA", "IOSFODNN7EXAMPLE"),
    concat!("AIza", "SyA1234567890abcdefghijklmnopqrstuvw"),
    concat!("npm", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!("hf", "_AbCdEfGhIjKlMnOpQrStUvWxYz0123456789"),
    concat!(
        "SG",
        ".AbCdEfGhIjKlMnOpQrStUv",
        ".WxYz0123456789AbCdEfGhIjKl"
    ),
    concat!(
        "eyJhbGciOiJIUzI1NiJ9",
        ".",
        "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
        ".",
        "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
    ),
];

#[test]
fn sec_masking_corpus_detects_known_formats() {
    for secret in SECRETS {
        for text in [
            secret.to_string(),
            format!("avant {secret} après"),
            format!("clé=\"{secret}\""),
            format!("été «{secret}» été"),
        ] {
            let masked = mask_secrets(&text);
            assert!(
                !masked.text.contains(secret),
                "not masked: {secret} in {}",
                masked.text
            );
            assert!(
                masked.text.contains(SECRET_MARK),
                "no mark: {}",
                masked.text
            );
            assert!(masked.count >= 1, "zero count for {secret}");
        }
    }
}

#[test]
fn sec_masking_corpus_key_values() {
    let cases = [
        (concat!("pass", "word=Hunter2!xyz"), "Hunter2!xyz"),
        (concat!("DB_PASS", "WORD: s3cr3t-Value"), "s3cr3t-Value"),
        (
            concat!("export ANTHROPIC_API_", "KEY=abc123DEF456"),
            "abc123DEF456",
        ),
        (concat!("MY_SEC", "RET=\"abcDEF123456\""), "abcDEF123456"),
        (concat!("api_", "key: 'q1w2e3r4t5y6'"), "q1w2e3r4t5y6"),
        (
            concat!("Authorization: Bea", "rer abcdef0123456789abcdef"),
            "abcdef0123456789abcdef",
        ),
        (
            concat!("curl -H 'Authorization: Ba", "sic dXNlcjpwYXNzd29yZA=='"),
            "dXNlcjpwYXNzd29yZA==",
        ),
        (
            concat!("postgres://user:", "Sup3rPass@db.example:5432/x"),
            "Sup3rPass",
        ),
        (
            concat!("client_sec", "ret=Zm9vYmFyYmF6MTIz"),
            "Zm9vYmFyYmF6MTIz",
        ),
        (
            concat!("\"access_", "token\": \"ya29.A0ARrdaM-abc123\""),
            "ya29.A0ARrdaM-abc123",
        ),
    ];
    for (text, secret) in cases {
        let masked = mask_secrets(text);
        assert!(
            !masked.text.contains(secret),
            "not masked in {text}: {}",
            masked.text
        );
        assert_eq!(masked.count, 1, "{text}: {}", masked.text);
    }
}

#[test]
fn sec_masking_corpus_private_key_block() {
    let text = concat!(
        "avant\n-----BEGIN OPENSSH ",
        "PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\nAAAA\n-----END OPENSSH ",
        "PRIVATE KEY-----\naprès"
    );
    let masked = mask_secrets(text);
    assert!(!masked.text.contains("b3BlbnNzaC1rZXktdjEAAAAA"));
    assert!(masked.text.starts_with("avant\n"));
    assert!(masked.text.ends_with("\naprès"));
    assert_eq!(masked.count, 1);
    // Block never closed: everything after is masked.
    let open = mask_secrets(concat!("x -----BEGIN RSA ", "PRIVATE KEY-----\nAAAA\nBBBB"));
    assert!(!open.text.contains("AAAA"));
}

#[test]
fn sec_masking_corpus_leaves_ordinary_text_alone() {
    let plain = [
        "La tâche sk-en-cours est terminée.",
        "commit 3f2a9c1b7e4d5f6a8b9c0d1e2f3a4b5c6d7e8f90",
        "uuid 5c4f50fb-aca6-464f-a394-68ab697dcf51",
        "password: required",
        "token: function",
        "the token is valid",
        "secret=false",
        "cat src/secret_manager.rs",
        "le mot de passe doit être changé",
        "https://example.com/a:b@c",
        "git@github.com:org/repo.git",
        "AKIA est un préfixe",
        "eyJ tout seul",
        "api_key: ${API_KEY}",
        "const token = getToken();",
        "fn secret(x: u32) -> u32 { x }",
        "é".repeat(50).leak(),
    ];
    for text in plain {
        let masked = mask_secrets(text);
        assert_eq!(masked.text, text, "false positive");
        assert_eq!(masked.count, 0, "{text}");
    }
}

#[test]
fn masking_is_idempotent_and_never_panics_on_multibyte_boundaries() {
    let once = mask_secrets(concat!(
        "a sk-ant-",
        "api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789 b"
    ));
    let twice = mask_secrets(&once.text);
    assert_eq!(once.text, twice.text);
    assert_eq!(twice.count, 0);
    // Prefixes cut by multibyte characters, at every position.
    let hostile = "ééé-----BEGIN ééé PRIVATE KEY-----é sk-é password=é ://é:é@é Bearer é eyJé.é.é";
    for start in 0..hostile.len() {
        if hostile.is_char_boundary(start) {
            let _ = mask_secrets(&hostile[start..]);
        }
    }
}
