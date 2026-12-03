// NexusOS — GPL-3.0-only.
//! Explicit source/power preferences, not network discovery or learned outcomes.
use crate::{
    session_profiles::{Review, Slot, Values},
    state::AppSettings,
};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    RemotePlay,
    Cloud,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Context {
    RemoteAc,
    RemoteBattery,
    CloudAc,
    CloudBattery,
}
impl Context {
    pub const ALL: [Self; 4] = [
        Self::RemoteAc,
        Self::RemoteBattery,
        Self::CloudAc,
        Self::CloudBattery,
    ];
    pub fn from_power(source: Source, ac_online: Option<bool>) -> Option<Self> {
        match (source, ac_online?) {
            (Source::RemotePlay, true) => Some(Self::RemoteAc),
            (Source::RemotePlay, false) => Some(Self::RemoteBattery),
            (Source::Cloud, true) => Some(Self::CloudAc),
            (Source::Cloud, false) => Some(Self::CloudBattery),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::RemoteAc => "Remote Play on AC",
            Self::RemoteBattery => "Remote Play on battery",
            Self::CloudAc => "Cloud Gaming on AC",
            Self::CloudBattery => "Cloud Gaming on battery",
        }
    }
    pub fn supports(self, slot: Slot) -> bool {
        match slot {
            Slot::Home | Slot::Hotspot => matches!(self, Self::RemoteAc | Self::RemoteBattery),
            Slot::Cloud => matches!(self, Self::CloudAc | Self::CloudBattery),
            Slot::Battery => true,
            Slot::Previous => false,
        }
    }
}
fn valid_slot<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Slot>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value)
        .ok()
        .filter(|s| *s != Slot::Previous))
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Bindings {
    #[serde(deserialize_with = "valid_slot")]
    remote_ac: Option<Slot>,
    #[serde(deserialize_with = "valid_slot")]
    remote_battery: Option<Slot>,
    #[serde(deserialize_with = "valid_slot")]
    cloud_ac: Option<Slot>,
    #[serde(deserialize_with = "valid_slot")]
    cloud_battery: Option<Slot>,
}
pub fn forgiving<'de, D: Deserializer<'de>>(d: D) -> Result<Bindings, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}
impl Bindings {
    pub fn get(self, context: Context) -> Option<Slot> {
        let slot = match context {
            Context::RemoteAc => self.remote_ac,
            Context::RemoteBattery => self.remote_battery,
            Context::CloudAc => self.cloud_ac,
            Context::CloudBattery => self.cloud_battery,
        }?;
        context.supports(slot).then_some(slot)
    }
    pub fn toggle(&mut self, context: Context, slot: Slot) -> Result<(), &'static str> {
        if !context.supports(slot) {
            return Err("This profile cannot be remembered for that source.");
        }
        let next = (self.get(context) != Some(slot)).then_some(slot);
        *match context {
            Context::RemoteAc => &mut self.remote_ac,
            Context::RemoteBattery => &mut self.remote_battery,
            Context::CloudAc => &mut self.cloud_ac,
            Context::CloudBattery => &mut self.cloud_battery,
        } = next;
        Ok(())
    }
}

pub fn suggestion(
    settings: &AppSettings,
    source: Source,
    ac_online: Option<bool>,
) -> Option<(Context, Review)> {
    if !settings.profile_prompts {
        return None;
    }
    let context = Context::from_power(source, ac_online)?;
    let slot = settings.profile_bindings.get(context)?;
    let saved = settings.session_profiles.get(slot)?;
    if saved == Values::capture(settings).ok()? {
        return None;
    }
    Some((context, Review::new(slot, settings).ok()?))
}

/// Launch payloads stay in memory and never enter profile files/reports.
#[derive(Debug, Clone)]
pub enum Intent {
    Cloud(Box<nexus_proto::models::LibraryCard>),
    Console { server_id: String, name: String },
    Wake(String),
}
impl Intent {
    pub fn source(&self) -> Source {
        match self {
            Self::Cloud(_) => Source::Cloud,
            _ => Source::RemotePlay,
        }
    }
    pub fn action(self) -> crate::ui::nexus::DashAction {
        use crate::ui::nexus::DashAction;
        match self {
            Self::Cloud(card) => DashAction::Play(*card),
            Self::Console { server_id, name } => DashAction::ConnectConsole { server_id, name },
            Self::Wake(id) => DashAction::WakeAndConnect(id),
        }
    }
}
pub struct Pending {
    pub intent: Intent,
    pub context: Context,
    pub review: Review,
    pub return_focus: Option<egui::Id>,
    pub focus_cancel: bool,
    pub show_saved: bool,
    pub error: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_profiles::Operation;
    fn settings() -> AppSettings {
        let s = AppSettings::default();
        let mut s = Review::new(Slot::Home, &s)
            .unwrap()
            .commit(&s, false, Operation::Save)
            .unwrap();
        s.bitrate_ceiling_kbps = 5000;
        s.profile_prompts = true;
        s.profile_bindings
            .toggle(Context::RemoteAc, Slot::Home)
            .unwrap();
        s
    }
    #[test]
    fn suggestions_require_opt_in_known_power_binding_saved_data_and_different_values() {
        let mut s = settings();
        assert!(suggestion(&s, Source::RemotePlay, Some(true)).is_some());
        assert!(suggestion(&s, Source::RemotePlay, None).is_none());
        assert!(suggestion(&s, Source::Cloud, Some(true)).is_none());
        assert!(suggestion(&s, Source::RemotePlay, Some(false)).is_none());
        s.profile_prompts = false;
        assert!(suggestion(&s, Source::RemotePlay, Some(true)).is_none());
        s.profile_prompts = true;
        s.bitrate_ceiling_kbps = 0;
        assert!(suggestion(&s, Source::RemotePlay, Some(true)).is_none());
    }
    #[test]
    fn bindings_reject_reserved_and_incompatible_slots_and_toggle_off() {
        let mut b = Bindings::default();
        assert!(b.toggle(Context::RemoteAc, Slot::Previous).is_err());
        assert!(b.toggle(Context::RemoteAc, Slot::Cloud).is_err());
        b.toggle(Context::CloudBattery, Slot::Battery).unwrap();
        assert_eq!(b.get(Context::CloudBattery), Some(Slot::Battery));
        b.toggle(Context::CloudBattery, Slot::Battery).unwrap();
        assert_eq!(b.get(Context::CloudBattery), None);
        let bad: Bindings = serde_json::from_str(
            r#"{"remoteAc":"cloud","cloudAc":"previous","remoteBattery":"unknown"}"#,
        )
        .unwrap();
        for c in Context::ALL {
            assert!(bad.get(c).is_none());
        }
    }
    #[test]
    fn matching_metadata_round_trips_and_bad_metadata_keeps_other_preferences() {
        let s = settings();
        assert_eq!(
            crate::settings::from_json(&crate::settings::to_json(&s)).unwrap(),
            s
        );
        let s = crate::settings::from_json(
            r#"{"nexus":{"profileBindings":42},"stream":{"frameRate":30}}"#,
        )
        .unwrap();
        assert_eq!(s.preferred_frame_rate, 30);
        assert_eq!(s.profile_bindings, Bindings::default());
        assert!(!s.profile_prompts);
    }
}
