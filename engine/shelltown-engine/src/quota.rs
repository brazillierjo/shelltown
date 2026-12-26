//! Claude and Codex quotas: the last known state of each provider, with its time.
//!
//! No hidden source: no keychain, no token, no undocumented web API. Only passive sources.
//! - **Claude Code**: the status line of the sessions Shelltown hosts (`statusline.rs`): `rate_limits.<window>.used_percentage`
//!   and `resets_at` in Unix seconds, seen for real with claude 2.1.292 on a subscription
//!   (engine/fixtures/statusline/claude-2.1.292.json).
//! - **Codex**: the `rate_limits` of the rollouts' `token_count` events (`primary`, `secondary`: `used_percent`,
//!   `window_minutes`, `resets_at` in Unix seconds; seen in codex-cli 0.167 rollouts), for hosted and observed threads alike.
//!
//! Without data, the provider is "unknown": never a guessed number. A window whose reset time has passed
//! is no longer shown (its value says nothing any more).
use crate::engine::{Audience, Engine};
use crate::util::now_ms;
use serde_json::Value;
use shelltown_core::protocol::*;

/// From this used share, a window is "close to the limit".
pub const NEAR_LIMIT_PERCENT: f64 = 80.0;

/// Beyond this, a percentage means nothing (overrun included): clamped before display.
const PERCENT_MAX: f64 = 1000.0;
/// A reset further away than this is wrong or hostile: capped.
const RESET_MAX_MS: u64 = 400 * 24 * 60 * 60 * 1000;
/// Longest window duration accepted (31 days). Beyond: unknown duration.
const DURATION_MAX_MINUTES: u64 = 31 * 24 * 60;
/// Known Claude Code windows. Another is accepted if its name is harmless, but it comes after these when sorting.
const CLAUDE_KNOWN: [&str; 4] = [
    "five_hour",
    "seven_day",
    "seven_day_opus",
    "seven_day_sonnet",
];
/// Windows kept per provider.
const WINDOWS_MAX: usize = 8;
/// Minimum gap between two `quota.updated` of the same provider: the last value wins.
const EMIT_MIN_GAP_MS: u64 = 1000;

#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    windows: Vec<QuotaWindow>,
    at: u64,
    source: QuotaProviderSource,
}

#[derive(Default)]
pub struct QuotaState {
    claude: Option<Snapshot>,
    codex: Option<Snapshot>,
    claude_emit: Throttle,
    codex_emit: Throttle,
}

/// Rate-limits the events: at most one per `EMIT_MIN_GAP_MS`, the last value always being sent eventually.
#[derive(Default, Debug)]
struct Throttle {
    last: Option<u64>,
    pending: bool,
}

impl Throttle {
    /// A change has just arrived: should it be emitted now? Otherwise it stays pending (`due`).
    fn change(&mut self, now: u64) -> bool {
        if self
            .last
            .is_none_or(|l| now.saturating_sub(l) >= EMIT_MIN_GAP_MS)
        {
            self.last = Some(now);
            self.pending = false;
            true
        } else {
            self.pending = true;
            false
        }
    }

    /// Is a change pending and has the gap elapsed?
    fn due(&mut self, now: u64) -> bool {
        if self.pending
            && self
                .last
                .is_none_or(|l| now.saturating_sub(l) >= EMIT_MIN_GAP_MS)
        {
            self.last = Some(now);
            self.pending = false;
            true
        } else {
            false
        }
    }
}

/// A window name that can neither mislead the display nor serve as a payload: `[a-z0-9_]`, 1 to 40 characters.
fn harmless_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The windows of a Codex rollout's `token_count` event (`payload.rate_limits`): the same two, in snake case
/// (`used_percent`, `window_minutes`, `resets_at` in Unix seconds).
pub fn rollout_windows(value: &Value, now: u64) -> Vec<QuotaWindow> {
    primary_secondary(value, ["used_percent", "window_minutes", "resets_at"], now)
}

/// Codex's `primary` and `secondary` windows; `keys` names the percentage, the duration in minutes and the reset.
fn primary_secondary(
    snapshot: &Value,
    [used, minutes, reset]: [&str; 3],
    now: u64,
) -> Vec<QuotaWindow> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|name| {
            let w = snapshot.get(*name)?.as_object()?;
            let percent = w
                .get(used)
                .and_then(Value::as_f64)
                .filter(|p| p.is_finite() && *p >= 0.0)?
                .min(PERCENT_MAX);
            Some(QuotaWindow {
                id: (*name).to_string(),
                duration_minutes: w
                    .get(minutes)
                    .and_then(Value::as_u64)
                    .filter(|m| (1..=DURATION_MAX_MINUTES).contains(m)),
                percent_used: Some(percent),
                resets_at: w
                    .get(reset)
                    .and_then(Value::as_f64)
                    .and_then(|v| unix_to_ms(v, now)),
                status: worse_status(QuotaWindowStatus::Ok, Some(percent)),
            })
        })
        .collect()
}

fn claude_duration(id: &str) -> Option<u64> {
    match id {
        "five_hour" => Some(300),
        k if k.starts_with("seven_day") => Some(10080),
        _ => None,
    }
}

/// The windows of a Claude Code status line (`hook.statusline`), checked again on this side: harmless names only, percentages
/// and resets bounded, known windows first; no percentage, an unknown state.
pub fn checked_windows(windows: Vec<HookStatuslineFrameRateLimits>, now: u64) -> Vec<QuotaWindow> {
    let mut out = Vec::new();
    for w in windows.into_iter().filter(|w| harmless_id(&w.id)) {
        let percent = w
            .used_percentage
            .filter(|p| p.is_finite() && *p >= 0.0)
            .map(|p| p.min(PERCENT_MAX));
        merge_window(
            &mut out,
            QuotaWindow {
                duration_minutes: claude_duration(&w.id),
                percent_used: percent,
                resets_at: w.resets_at.map(|r| r.min(now.saturating_add(RESET_MAX_MS))),
                status: worse_status(QuotaWindowStatus::Unknown, percent),
                id: w.id,
            },
        );
    }
    out
}

/// Unix seconds (or, if the value is already huge, milliseconds) to milliseconds, capped at `now` + 400 days.
fn unix_to_ms(v: f64, now: u64) -> Option<u64> {
    if !v.is_finite() || v <= 0.0 {
        return None;
    }
    let ms = if v > 1e11 { v } else { v * 1000.0 };
    Some((ms as u64).min(now.saturating_add(RESET_MAX_MS)))
}

/// Replaces the window of the same name, sorts (known first) and bounds. A hostile stream neither grows the list nor
/// evicts a known window: the known ones are at most `CLAUDE_KNOWN.len()`, so always within the first `WINDOWS_MAX`.
fn merge_window(windows: &mut Vec<QuotaWindow>, window: QuotaWindow) {
    windows.retain(|w| w.id != window.id);
    windows.push(window);
    windows.sort_by(|a, b| {
        let known = |w: &QuotaWindow| !CLAUDE_KNOWN.contains(&w.id.as_str());
        (known(a), &a.id).cmp(&(known(b), &b.id))
    });
    windows.truncate(WINDOWS_MAX);
}

fn rank(s: QuotaWindowStatus) -> u8 {
    match s {
        QuotaWindowStatus::Unknown => 0,
        QuotaWindowStatus::Ok => 1,
        QuotaWindowStatus::Warning => 2,
        QuotaWindowStatus::LimitReached => 3,
    }
}

/// The worst of the state announced by the source and the one the percentage implies.
fn worse_status(status: QuotaWindowStatus, percent: Option<f64>) -> QuotaWindowStatus {
    let by_percent = match percent {
        Some(p) if p >= 100.0 => QuotaWindowStatus::LimitReached,
        Some(p) if p >= NEAR_LIMIT_PERCENT => QuotaWindowStatus::Warning,
        Some(_) => QuotaWindowStatus::Ok,
        None => QuotaWindowStatus::Unknown,
    };
    if rank(by_percent) > rank(status) {
        by_percent
    } else {
        status
    }
}

fn provider_state(windows: &[QuotaWindow]) -> QuotaProviderState {
    windows
        .iter()
        .map(|w| w.status)
        .max_by_key(|s| rank(*s))
        .map_or(QuotaProviderState::Unknown, |s| match s {
            QuotaWindowStatus::Unknown => QuotaProviderState::Unknown,
            QuotaWindowStatus::Ok => QuotaProviderState::Normal,
            QuotaWindowStatus::Warning => QuotaProviderState::NearLimit,
            QuotaWindowStatus::LimitReached => QuotaProviderState::LimitReached,
        })
}

/// The provider as the client sees it.
fn provider(
    which: QuotaProviderProvider,
    installed: bool,
    snap: Option<&Snapshot>,
    now: u64,
) -> QuotaProvider {
    // A window already reset says nothing any more: it is dropped rather than showing a stale value.
    let live: Vec<QuotaWindow> = snap
        .map(|s| {
            s.windows
                .iter()
                .filter(|w| w.resets_at.is_none_or(|r| r > now))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if live.is_empty() {
        return QuotaProvider {
            provider: which,
            availability: if installed {
                QuotaProviderAvailability::Unknown
            } else {
                QuotaProviderAvailability::NotInstalled
            },
            state: QuotaProviderState::Unknown,
            windows: Vec::new(),
            updated_at: None,
            source: QuotaProviderSource::None,
        };
    }
    QuotaProvider {
        provider: which,
        availability: QuotaProviderAvailability::Known,
        state: provider_state(&live),
        windows: live,
        updated_at: snap.map(|s| s.at),
        source: snap.map_or(QuotaProviderSource::None, |s| s.source),
    }
}

/// Fictitious demo-mode quotas: one provider at 35 %, the other close to the limit. Never shown outside the demo.
fn simulated(now: u64) -> Vec<QuotaProvider> {
    let min = 60_000;
    let win = |id: &str, mins: u64, percent: f64, resets_in: u64| QuotaWindow {
        id: id.to_string(),
        duration_minutes: Some(mins),
        percent_used: Some(percent),
        resets_at: Some(now + resets_in),
        status: worse_status(QuotaWindowStatus::Ok, Some(percent)),
    };
    let make = |which, windows: Vec<QuotaWindow>| QuotaProvider {
        provider: which,
        availability: QuotaProviderAvailability::Known,
        state: provider_state(&windows),
        windows,
        updated_at: Some(now),
        source: QuotaProviderSource::Simulation,
    };
    vec![
        make(
            QuotaProviderProvider::Claude,
            vec![
                win("five_hour", 300, 35.0, 134 * min),
                win("seven_day", 10080, 48.0, 3 * 24 * 60 * min),
            ],
        ),
        make(
            QuotaProviderProvider::Codex,
            vec![
                win("primary", 300, 91.0, 41 * min),
                win("secondary", 10080, 63.0, 2 * 24 * 60 * min),
            ],
        ),
    ]
}

impl Engine {
    /// Claude then Codex, from the last known state (or the simulation in demo mode).
    pub(crate) fn quota_providers(&mut self) -> Vec<QuotaProvider> {
        let now = now_ms();
        if self.demo_status.active {
            return simulated(now);
        }
        let claude_installed = self.resolve_claude().is_some();
        let codex_installed = self.codex.bin.is_some();
        vec![
            provider(
                QuotaProviderProvider::Claude,
                claude_installed,
                self.quota.claude.as_ref(),
                now,
            ),
            provider(
                QuotaProviderProvider::Codex,
                codex_installed,
                self.quota.codex.as_ref(),
                now,
            ),
        ]
    }

    /// The windows of a Claude Code status line: they replace the previous ones (the CLI gives all it knows at once).
    pub(crate) fn quota_claude_windows(
        &mut self,
        windows: Vec<HookStatuslineFrameRateLimits>,
        now: u64,
    ) {
        let windows = checked_windows(windows, now);
        if !windows.is_empty() {
            self.quota_store(
                QuotaProviderProvider::Claude,
                windows,
                now,
                QuotaProviderSource::Statusline,
            );
        }
    }

    /// When a `quota.updated` held back by the rate limit is due.
    pub(crate) fn quota_next_wake(&self) -> Option<u64> {
        let held = |t: &Throttle| t.pending.then(|| t.last.unwrap_or(0) + EMIT_MIN_GAP_MS);
        [held(&self.quota.claude_emit), held(&self.quota.codex_emit)]
            .into_iter()
            .flatten()
            .min()
    }

    /// Emits the changes kept by the rate limit, as soon as the gap has elapsed.
    pub(crate) fn quota_tick(&mut self, now: u64) {
        if self.quota.claude_emit.due(now) {
            self.quota_emit(QuotaProviderProvider::Claude);
        }
        if self.quota.codex_emit.due(now) {
            self.quota_emit(QuotaProviderProvider::Codex);
        }
    }

    /// The windows of a Codex rollout (`RolloutState::rate_limits`): only a reading more recent than the one held counts,
    /// whichever thread and source it comes from.
    pub(crate) fn quota_codex_rollout(&mut self, state: &shelltown_core::codexlog::RolloutState) {
        let Some((at, value)) = &state.rate_limits else {
            return;
        };
        let newer = self.quota.codex.as_ref().is_none_or(|s| *at > s.at);
        let now = now_ms();
        if !newer || *at > now.saturating_add(60_000) {
            return;
        }
        let windows = rollout_windows(value, now);
        if !windows.is_empty() {
            self.quota_store(
                QuotaProviderProvider::Codex,
                windows,
                *at,
                QuotaProviderSource::Rollout,
            );
        }
    }

    fn quota_store(
        &mut self,
        which: QuotaProviderProvider,
        windows: Vec<QuotaWindow>,
        at: u64,
        source: QuotaProviderSource,
    ) {
        let slot = match which {
            QuotaProviderProvider::Claude => &mut self.quota.claude,
            QuotaProviderProvider::Codex => &mut self.quota.codex,
        };
        let changed = slot
            .as_ref()
            .is_none_or(|s| s.windows != windows || s.source != source);
        *slot = Some(Snapshot {
            windows,
            at,
            source,
        });
        if !changed || self.demo_status.active {
            return;
        }
        let throttle = match which {
            QuotaProviderProvider::Claude => &mut self.quota.claude_emit,
            QuotaProviderProvider::Codex => &mut self.quota.codex_emit,
        };
        if throttle.change(now_ms()) {
            self.quota_emit(which);
        }
    }

    fn quota_emit(&mut self, which: QuotaProviderProvider) {
        if self.demo_status.active {
            return;
        }
        if let Some(p) = self
            .quota_providers()
            .into_iter()
            .find(|p| p.provider == which)
        {
            self.emit(
                "quota.updated",
                Audience::All,
                None,
                &QuotaUpdatedEvent { provider: p },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// "Now" for the tests: a little before the 1_794_028_040 s resets of the examples.
    const NOW: u64 = 1_794_000_000_000;

    fn win(id: &str) -> QuotaWindow {
        QuotaWindow {
            id: id.into(),
            duration_minutes: None,
            percent_used: Some(1.0),
            resets_at: None,
            status: QuotaWindowStatus::Ok,
        }
    }

    #[test]
    fn without_data_the_provider_is_unknown_or_absent() {
        let p = provider(QuotaProviderProvider::Codex, true, None, 1_000);
        assert_eq!(
            (p.availability, p.state, p.source),
            (
                QuotaProviderAvailability::Unknown,
                QuotaProviderState::Unknown,
                QuotaProviderSource::None
            )
        );
        assert!(p.windows.is_empty() && p.updated_at.is_none());
        let absent = provider(QuotaProviderProvider::Codex, false, None, 1_000);
        assert_eq!(absent.availability, QuotaProviderAvailability::NotInstalled);
    }

    #[test]
    fn a_window_that_was_reset_is_no_longer_shown() {
        let snap = Snapshot {
            windows: vec![
                QuotaWindow {
                    id: "five_hour".into(),
                    duration_minutes: Some(300),
                    percent_used: Some(90.0),
                    resets_at: Some(5_000),
                    status: QuotaWindowStatus::Warning,
                },
                QuotaWindow {
                    id: "seven_day".into(),
                    duration_minutes: Some(10080),
                    percent_used: Some(10.0),
                    resets_at: Some(900_000),
                    status: QuotaWindowStatus::Ok,
                },
            ],
            at: 100,
            source: QuotaProviderSource::Statusline,
        };
        let p = provider(QuotaProviderProvider::Claude, true, Some(&snap), 10_000);
        assert_eq!(p.source, QuotaProviderSource::Statusline);
        assert_eq!(p.windows.len(), 1);
        assert_eq!(p.windows[0].id, "seven_day");
        assert_eq!(p.state, QuotaProviderState::Normal);
        let gone = provider(QuotaProviderProvider::Claude, true, Some(&snap), 2_000_000);
        assert_eq!(gone.availability, QuotaProviderAvailability::Unknown);
    }

    #[test]
    fn the_simulation_has_one_provider_at_35_and_the_other_near_the_limit() {
        let s = simulated(1_000_000);
        assert_eq!(s[0].windows[0].percent_used, Some(35.0));
        assert_eq!(s[0].state, QuotaProviderState::Normal);
        assert_eq!(s[1].state, QuotaProviderState::NearLimit);
        assert!(s
            .iter()
            .all(|p| p.source == QuotaProviderSource::Simulation));
    }

    #[test]
    fn unknown_values_do_not_evict_known_windows() {
        let mut windows = Vec::new();
        // The known ones arrive first, then a flood of names that sort before them (`a…`).
        for id in CLAUDE_KNOWN {
            merge_window(&mut windows, win(id));
        }
        for n in 0..50 {
            merge_window(&mut windows, win(&format!("a{n:02}")));
        }
        assert_eq!(windows.len(), WINDOWS_MAX);
        for id in CLAUDE_KNOWN {
            assert!(windows.iter().any(|w| w.id == id), "{id} evicted");
        }
        // And the reverse: unknown ones already there do not block a known one that arrives later.
        let mut windows = Vec::new();
        for n in 0..50 {
            merge_window(&mut windows, win(&format!("a{n:02}")));
        }
        merge_window(&mut windows, win("five_hour"));
        assert_eq!(windows[0].id, "five_hour");
    }

    #[test]
    fn emissions_are_spaced_out_and_the_last_value_wins() {
        let mut t = Throttle::default();
        assert!(t.change(10_000), "the first goes through at once");
        assert!(!t.change(10_100), "held back");
        assert!(!t.change(10_900), "held back again");
        assert!(!t.due(10_950), "the gap has not elapsed");
        assert!(t.due(11_000), "emitted eventually, only once");
        assert!(!t.due(12_000), "nothing pending any more");
        assert!(t.change(12_100), "after a gap, immediate again");
    }

    #[test]
    fn a_codex_rollout_token_count_gives_both_windows_and_its_time() {
        // The shape of codex-cli 0.167's `event_msg` `token_count` (values made up).
        let v = json!({"limit_id": "codex", "limit_name": null,
            "primary": {"used_percent": 51.0, "window_minutes": 300, "resets_at": 1_794_028_040},
            "secondary": {"used_percent": 12.0, "window_minutes": 10080, "resets_at": 1_794_320_000},
            "credits": {"has_credits": false, "unlimited": false, "balance": "0"}, "plan_type": "plus"});
        let w = rollout_windows(&v, NOW);
        assert_eq!(w.len(), 2);
        assert_eq!(
            (w[0].id.as_str(), w[0].duration_minutes, w[0].percent_used),
            ("primary", Some(300), Some(51.0))
        );
        assert_eq!(w[0].resets_at, Some(1_794_028_040_000));
        assert_eq!(w[1].duration_minutes, Some(10080));
        assert_eq!(w[1].status, QuotaWindowStatus::Ok);
        assert!(rollout_windows(&json!({"primary": {"used_percent": "half"}}), NOW).is_empty());
        assert!(rollout_windows(&json!(null), NOW).is_empty());
    }

    #[test]
    fn status_line_windows_are_checked_again_and_a_missing_percentage_is_unknown() {
        let w = |id: &str, p: Option<f64>| HookStatuslineFrameRateLimits {
            id: id.into(),
            used_percentage: p,
            resets_at: Some(u64::MAX),
        };
        let out = checked_windows(
            vec![
                w("seven_day", Some(58.0)),
                w("Five Hour", Some(1.0)),
                w("five_hour", None),
                w("x", Some(1e9)),
            ],
            NOW,
        );
        let ids: Vec<&str> = out.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["five_hour", "seven_day", "x"]);
        assert_eq!(out[0].status, QuotaWindowStatus::Unknown);
        assert_eq!(out[0].duration_minutes, Some(300));
        assert_eq!(out[1].status, QuotaWindowStatus::Ok);
        assert_eq!(out[1].resets_at, Some(NOW + RESET_MAX_MS));
        assert_eq!(out[2].percent_used, Some(PERCENT_MAX));
        assert_eq!(out[2].status, QuotaWindowStatus::LimitReached);
    }
}
