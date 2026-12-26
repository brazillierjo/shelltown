//! Settings read and written (a permissive default waits for its native gesture), and the small requests beside them:
//! quotas, sounds, the permission surface.
use super::Res;
use crate::conn::ConnId;
use crate::engine::{Audience, Engine, PRINCIPAL};
use crate::settings::{Check, Scope as SettingsScope, SettingsState, READ_ONLY};
use crate::util::log;
use shelltown_core::label::Label;
use shelltown_core::neutralize::neutralize_line;
use shelltown_core::protocol::*;

impl Engine {
    pub(super) fn h_quota_get(&mut self, _conn: ConnId, _p: QuotaGetParams) -> Res<QuotaGetResult> {
        Ok(QuotaGetResult {
            providers: self.quota_providers(),
        })
    }

    pub(super) fn h_sound_play(
        &mut self,
        _conn: ConnId,
        p: SoundPlayParams,
    ) -> Res<SoundPlayResult> {
        Ok(SoundPlayResult {
            routed: self
                .decisions
                .as_ref()
                .is_some_and(|d| d.play_sound(p.name.as_str(), p.looking, p.preview)),
        })
    }

    pub(super) fn h_settings_get(
        &mut self,
        _conn: ConnId,
        _p: SettingsGetParams,
    ) -> Res<SettingsGetResult> {
        Ok(SettingsGetResult {
            engine: self.settings.engine.clone(),
            principal: self.settings.principal.clone(),
            read_only: READ_ONLY.iter().map(|k| (*k).to_string()).collect(),
        })
    }

    pub(super) fn h_settings_set(
        &mut self,
        conn: ConnId,
        p: SettingsSetParams,
    ) -> Res<SettingsSetResult> {
        let (scope, scope_text, event_scope) = match p.scope {
            SettingsSetParamsScope::Engine => (
                SettingsScope::Engine,
                "engine",
                SettingsUpdatedEventScope::Engine,
            ),
            SettingsSetParamsScope::Principal => (
                SettingsScope::Principal,
                "principal",
                SettingsUpdatedEventScope::Principal,
            ),
        };
        let mut values = p.values;
        // The defaults of new conversations first: a permissive one waits for its native gesture (`modes.rs`).
        let modes = if scope == SettingsScope::Engine {
            self.mode_writes(conn, &mut values)
        } else {
            Default::default()
        };
        let mut applied = modes.kept;
        let mut rejected = modes.rejected;
        for (key, value) in values {
            match SettingsState::check(scope, &key, &value) {
                Check::Ok => {
                    if let Err(e) = self.store.setting_put(scope_text, PRINCIPAL, &key, &value) {
                        log("store.setting_put", &e.to_string());
                        rejected.push(SettingsSetResultRejected {
                            key,
                            reason: Label::new("settings.invalid_value"),
                        });
                        continue;
                    }
                    self.settings.load(scope, &key, value.clone());
                    applied.insert(key, value);
                }
                Check::Rejected(reason) => rejected.push(SettingsSetResultRejected {
                    key: neutralize_line(&key, 80),
                    reason,
                }),
            }
        }
        self.mode_seals_drop(&modes.cautious, &applied);
        self.settings_followed(&applied);
        // The person's own choice of a comfort setting holds against agents for a while (`mcp.rs`).
        if scope == SettingsScope::Principal {
            self.mcp_person_wrote(&applied);
        }
        if !applied.is_empty() {
            let actor = self.actor(conn);
            self.emit(
                "settings.updated",
                Audience::All,
                Some(&actor),
                &SettingsUpdatedEvent {
                    scope: event_scope,
                    values: applied.clone(),
                },
            );
        }
        Ok(SettingsSetResult {
            applied,
            rejected,
            gestures: modes.gestures,
        })
    }

    /// What written settings set in motion beyond the engine's own state: which sessions are shown, the notch's language, screen
    /// and sounds. Also after a change an agent made through the MCP server (`mcp.rs`).
    pub(crate) fn settings_followed(&mut self, applied: &Settings) {
        if applied.keys().any(|k| k.starts_with("visibility.")) {
            self.visibility_changed();
        }
        if applied.contains_key("locale") {
            if let Some(d) = &self.decisions {
                d.set_locale(self.settings.locale());
            }
        }
        if applied.contains_key("notch.screen") {
            if let Some(d) = &self.decisions {
                d.set_notch_screen(self.settings.notch_screen());
            }
        }
        if applied.keys().any(|key| key.starts_with("sound."))
            || applied.contains_key("notify.notch")
        {
            if let Some(d) = &self.decisions {
                d.set_sound(self.settings.sound());
                d.set_notch_external(self.settings.principal_bool("notify.notch", true));
            }
        }
    }

    // Reason: a request handler: `call!` in `dispatch` calls every handler as a method.
    #[allow(clippy::unused_self)]
    pub(super) fn h_permission_open_surface(
        &mut self,
        _conn: ConnId,
        _p: PermissionOpenSurfaceParams,
    ) -> Res<PermissionOpenSurfaceResult> {
        Ok(PermissionOpenSurfaceResult {
            opened: false,
            reason: Some(Label::new("surface.absent")),
        })
    }
}
