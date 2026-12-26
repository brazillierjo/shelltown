//! Checking a `meeting.create` request: the subject and the agents' names neutralized and bounded, the counts within the
//! caps chosen in Settings.
use super::{DEFAULT_TURNS, MAX_AGENTS, MAX_TURNS, MIN_AGENTS};
use crate::sessions::valid_model;
use shelltown_core::neutralize::{neutralize_line, neutralize_text};
use shelltown_core::protocol::MeetingCreateParams;

const SUBJECT_MAX: usize = 600;
const NAME_MAX: usize = 60;

/// What `meeting.create` asks for, once validated and neutralized.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) subject: String,
    pub(super) names: Vec<String>,
    pub(super) max_turns: u64,
}

/// Caps chosen in Settings (decision 0019): they can be lowered, never exceed the fixed limits of the module (`MAX_AGENTS`,
/// `MAX_TURNS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Limits {
    max_agents: usize,
    max_turns: u64,
    default_turns: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_agents: MAX_AGENTS,
            max_turns: MAX_TURNS,
            default_turns: DEFAULT_TURNS,
        }
    }
}

impl Limits {
    /// Read from the settings; a missing or out-of-range value keeps the fixed limit.
    pub(super) fn from_settings(s: &crate::settings::SettingsState) -> Limits {
        let d = Limits::default();
        let max_agents = s
            .engine_u64("meetings.maxAgents")
            .map_or(d.max_agents, |n| (n as usize).clamp(MIN_AGENTS, MAX_AGENTS));
        let max_turns = s
            .engine_u64("meetings.maxTurns")
            .map_or(d.max_turns, |n| n.clamp(1, MAX_TURNS));
        let default_turns = s
            .engine_u64("meetings.defaultTurns")
            .map_or(d.default_turns, |n| n.clamp(1, MAX_TURNS))
            .min(max_turns);
        Limits {
            max_agents,
            max_turns,
            default_turns,
        }
    }
}

/// Why a `meeting.create` request is refused: the subject is too long (`too_large`, as the protocol says), or anything else is
/// out of bounds (`bad_request`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Bad,
    TooLarge,
}

/// What a `meeting.create` request asks for, or why it is refused.
pub(super) fn validate(p: &MeetingCreateParams, limits: &Limits) -> Result<Plan, Refusal> {
    if p.idempotency_key.len() < 8 || p.idempotency_key.len() > 64 {
        return Err(Refusal::Bad);
    }
    let subject = neutralize_text(&p.subject).trim().to_string();
    if subject.is_empty() {
        return Err(Refusal::Bad);
    }
    if subject.chars().count() > SUBJECT_MAX {
        return Err(Refusal::TooLarge);
    }
    if !(MIN_AGENTS..=limits.max_agents).contains(&p.agents.len()) {
        return Err(Refusal::Bad);
    }
    let max_turns = p.max_turns.unwrap_or(limits.default_turns);
    if max_turns == 0 || max_turns > limits.max_turns {
        return Err(Refusal::Bad);
    }
    if p.model.as_ref().is_some_and(|m| !valid_model(m)) {
        return Err(Refusal::Bad);
    }
    let names = p
        .agents
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let given = a
                .role
                .as_deref()
                .map(|r| neutralize_line(r, NAME_MAX))
                .unwrap_or_default();
            if given.is_empty() {
                format!("Agent {}", i + 1)
            } else {
                given
            }
        })
        .collect();
    Ok(Plan {
        subject,
        names,
        max_turns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shelltown_core::protocol::MeetingCreateParamsAgents;

    #[test]
    fn a_request_is_validated_and_defaults_are_the_documented_ones() {
        let base = || MeetingCreateParams {
            subject: "  Sujet \u{1b}[0m ".into(),
            project_id: None,
            agents: vec![
                MeetingCreateParamsAgents {
                    role: Some("Architecte".into()),
                    agent: None,
                },
                MeetingCreateParamsAgents {
                    role: None,
                    agent: None,
                },
            ],
            max_turns: None,
            model: Some("haiku".into()),
            idempotency_key: "abcdefgh".into(),
        };
        let plan = validate(&base(), &Limits::default()).expect("valid");
        assert_eq!(plan.subject, "Sujet");
        assert_eq!(
            plan.names,
            vec!["Architecte".to_string(), "Agent 2".to_string()]
        );
        assert_eq!(plan.max_turns, DEFAULT_TURNS);
        let mut p = base();
        p.agents.truncate(1);
        assert!(validate(&p, &Limits::default()).is_err(), "a single agent");
        let mut p = base();
        p.agents = (0..5)
            .map(|_| MeetingCreateParamsAgents {
                role: None,
                agent: None,
            })
            .collect();
        assert!(validate(&p, &Limits::default()).is_err(), "five agents");
        let mut p = base();
        p.max_turns = Some(MAX_TURNS + 1);
        assert!(validate(&p, &Limits::default()).is_err(), "cap too high");
        // Caps lowered in Settings: fewer agents, fewer turns, and a default that does not exceed the cap.
        let low = Limits {
            max_agents: 3,
            max_turns: 6,
            default_turns: 6,
        };
        let mut four = base();
        four.max_turns = None;
        four.agents = (0..4)
            .map(|_| MeetingCreateParamsAgents {
                role: None,
                agent: None,
            })
            .collect();
        assert!(validate(&four, &low).is_err(), "four agents above the cap");
        assert!(validate(&four, &Limits::default()).is_ok());
        let mut long = base();
        long.max_turns = Some(7);
        assert!(validate(&long, &low).is_err(), "7 turns above the cap");
        long.max_turns = None;
        assert_eq!(validate(&long, &low).unwrap().max_turns, 6);
        p.max_turns = Some(0);
        assert!(validate(&p, &Limits::default()).is_err());
        let mut p = base();
        p.subject = "   ".into();
        assert!(validate(&p, &Limits::default()).is_err(), "empty subject");
        let mut p = base();
        p.model = Some("--dangerous".into());
        assert!(validate(&p, &Limits::default()).is_err(), "hostile model");
        let mut p = base();
        p.idempotency_key = "court".into();
        assert_eq!(validate(&p, &Limits::default()), Err(Refusal::Bad));
        // A subject over the limit is `too_large`, as the protocol lists it; one at the limit passes.
        let mut p = base();
        p.subject = "a".repeat(SUBJECT_MAX + 1);
        assert_eq!(validate(&p, &Limits::default()), Err(Refusal::TooLarge));
        p.subject = "a".repeat(SUBJECT_MAX);
        assert!(validate(&p, &Limits::default()).is_ok());
    }
}
