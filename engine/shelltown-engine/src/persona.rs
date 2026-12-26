//! Role, appearance and desk of an agent (issues #2, #79).
//!
//! The choice is stored with the session (`Session.persona`, in the engine database): the web view keeps nothing. Nothing free-form
//! becomes a drawing: the appearance is made of bounded indices into the theme palette, the objects from a closed list, and the role
//! alone is text, neutralized and masked like any text coming from outside. A desk never chosen (`desk: None`) gets objects drawn
//! from the seed by the client; a chosen empty desk (`Some([])`) stays bare.
use shelltown_core::neutralize::{mask_secrets, neutralize_line};
use shelltown_core::protocol::*;

/// Maximum length of a role, in characters.
const ROLE_MAX: usize = 24;

fn look_in_range(look: &AgentLook) -> bool {
    look.skin <= 4 && look.hair <= 5 && look.shirt <= 6 && look.pants <= 2 && look.tie <= 6
}

/// Three objects at most, each once.
fn desk_ok(items: &[DeskItem]) -> bool {
    items.len() <= 3
        && items
            .iter()
            .enumerate()
            .all(|(i, d)| !items[..i].contains(d))
}

fn clean_role(raw: &str) -> Option<String> {
    let line = neutralize_line(&mask_secrets(raw).text, ROLE_MAX);
    (!line.is_empty()).then_some(line)
}

/// The choice after the request. `Err(())`: request refused (`bad_request`). `Ok(None)`: nothing is chosen anymore.
pub fn apply(old: Option<&Persona>, p: &SessionCustomizeParams) -> Result<Option<Persona>, ()> {
    let mut next = old.cloned().unwrap_or(Persona {
        role: None,
        look: None,
        desk: None,
    });
    if let Some(role) = &p.role {
        next.role = role.as_deref().and_then(clean_role);
    }
    if let Some(look) = &p.look {
        if look.as_ref().is_some_and(|l| !look_in_range(l)) {
            return Err(());
        }
        next.look.clone_from(look);
    }
    if let Some(desk) = &p.desk {
        if desk.as_deref().is_some_and(|d| !desk_ok(d)) {
            return Err(());
        }
        next.desk.clone_from(desk);
    }
    let empty = next.role.is_none() && next.look.is_none() && next.desk.is_none();
    Ok((!empty).then_some(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> SessionCustomizeParams {
        SessionCustomizeParams {
            session_id: "ses_x".into(),
            role: None,
            look: None,
            desk: None,
        }
    }

    fn look() -> AgentLook {
        AgentLook {
            skin: 2,
            hair: 5,
            style: AgentStyle::Bun,
            shirt: 6,
            pants: 1,
            accessory: AgentLookAccessory::Glasses,
            tie: 3,
        }
    }

    #[test]
    fn each_absent_field_stays_as_it_is() {
        let first = apply(
            None,
            &SessionCustomizeParams {
                role: Some(Some("Architecte".into())),
                look: Some(Some(look())),
                desk: Some(Some(vec![DeskItem::Plant, DeskItem::Mug])),
                ..params()
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(first.role.as_deref(), Some("Architecte"));
        let second = apply(
            Some(&first),
            &SessionCustomizeParams {
                desk: Some(Some(vec![DeskItem::Lamp])),
                ..params()
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(second.role.as_deref(), Some("Architecte"));
        assert_eq!(second.look, Some(look()));
        assert_eq!(second.desk, Some(vec![DeskItem::Lamp]));
    }

    #[test]
    fn null_goes_back_to_the_origin_and_all_empty_clears() {
        let first = apply(
            None,
            &SessionCustomizeParams {
                role: Some(Some("Relecteur".into())),
                look: Some(Some(look())),
                ..params()
            },
        )
        .unwrap();
        let reset = apply(
            first.as_ref(),
            &SessionCustomizeParams {
                look: Some(None),
                role: Some(None),
                ..params()
            },
        )
        .unwrap();
        assert!(reset.is_none());
    }

    #[test]
    fn a_bare_desk_is_a_choice_and_null_goes_back_to_the_draw() {
        let bare = apply(
            None,
            &SessionCustomizeParams {
                desk: Some(Some(Vec::new())),
                ..params()
            },
        )
        .unwrap()
        .expect("a chosen bare desk is kept");
        assert_eq!(bare.desk, Some(Vec::new()));
        let drawn = apply(
            Some(&bare),
            &SessionCustomizeParams {
                desk: Some(None),
                ..params()
            },
        )
        .unwrap();
        assert!(drawn.is_none(), "back to the draw, nothing chosen any more");
    }

    #[test]
    fn out_of_range_values_are_refused() {
        let mut bad = look();
        bad.skin = 5;
        assert!(apply(
            None,
            &SessionCustomizeParams {
                look: Some(Some(bad)),
                ..params()
            }
        )
        .is_err());
        let mut bad = look();
        bad.tie = 7;
        assert!(apply(
            None,
            &SessionCustomizeParams {
                look: Some(Some(bad)),
                ..params()
            }
        )
        .is_err());
        let four = vec![
            DeskItem::Plant,
            DeskItem::Photo,
            DeskItem::Mug,
            DeskItem::Lamp,
        ];
        assert!(apply(
            None,
            &SessionCustomizeParams {
                desk: Some(Some(four)),
                ..params()
            }
        )
        .is_err());
        let twice = vec![DeskItem::Plant, DeskItem::Plant];
        assert!(apply(
            None,
            &SessionCustomizeParams {
                desk: Some(Some(twice)),
                ..params()
            }
        )
        .is_err());
    }

    #[test]
    fn the_role_is_neutralized_masked_and_cut() {
        let r = |s: &str| {
            apply(
                None,
                &SessionCustomizeParams {
                    role: Some(Some(s.into())),
                    ..params()
                },
            )
            .unwrap()
            .and_then(|p| p.role)
        };
        assert_eq!(
            r("  \u{1b}[31mDébogueur\u{1b}[0m \n"),
            Some("Débogueur".to_string())
        );
        assert_eq!(r("   "), None);
        assert!(r(&"x".repeat(80)).unwrap().chars().count() <= ROLE_MAX);
        assert!(!r("sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
            .unwrap()
            .contains("AAAAAAAA"));
    }
}
