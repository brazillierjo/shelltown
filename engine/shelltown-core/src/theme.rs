//! Stable assignment of a room's theme. The choice is made once, at creation, then kept in the database.

/// Project room themes, those of `web/src/art/decor/themes.ts`.
pub const PROJECT_THEMES: [&str; 8] = [
    "bois",
    "studio",
    "bistrot",
    "asie",
    "trattoria",
    "loft",
    "deco",
    "nuit",
];
/// Theme reserved for the break room.
pub const BREAK_THEME: &str = "pause";

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Picks a project's theme: the least used one, starting from a position that depends on the project.
pub fn theme_for(project_id: &str, used: &[&str]) -> &'static str {
    let count = |theme: &str| used.iter().filter(|u| **u == theme).count();
    let start = (fnv1a(project_id) % PROJECT_THEMES.len() as u64) as usize;
    let mut best = PROJECT_THEMES[start];
    let mut best_count = count(best);
    for offset in 1..PROJECT_THEMES.len() {
        let candidate = PROJECT_THEMES[(start + offset) % PROJECT_THEMES.len()];
        let c = count(candidate);
        if c < best_count {
            best = candidate;
            best_count = c;
        }
    }
    best
}

/// Theme known to the engine.
pub fn is_known_theme(theme: &str) -> bool {
    theme == BREAK_THEME || PROJECT_THEMES.contains(&theme)
}
