use neisora_player::equalizer::Equalizer;
use serde::{Deserialize, Serialize};
use std::io::Read;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profiles {
    slot: usize,
    slots: [Equalizer; 2],
}

impl Profiles {
    pub fn valid(&self) -> bool {
        self.slot < 2 && self.slots.iter().all(|eq| eq.validate().is_ok())
    }
    pub fn active(&self) -> Equalizer {
        self.slots[self.slot].clone()
    }
    pub fn read(directory: &std::path::Path) -> Self {
        let mut bytes = Vec::new();
        std::fs::File::open(directory.join("equalizer.json"))
            .ok()
            .and_then(|f| f.take(8193).read_to_end(&mut bytes).ok())
            .filter(|n| *n <= 8192)
            .and_then(|_| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(Self::valid)
            .unwrap_or_default()
    }
}

use super::{state, Backend};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bank {
    base: Profiles,
    named: BTreeMap<String, Profiles>,
    devices: BTreeMap<String, String>,
    manual: String,
    #[serde(skip)]
    device: String,
    #[serde(skip)]
    route: String,
    #[serde(skip)]
    selected: String,
    #[serde(skip)]
    revision: u64,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 36
        && !name.chars().any(char::is_control)
}
impl Bank {
    pub fn read(directory: &std::path::Path) -> Self {
        let mut bytes = Vec::new();
        let mut bank = std::fs::File::open(directory.join("eq-profiles.json"))
            .ok()
            .and_then(|f| f.take(262145).read_to_end(&mut bytes).ok())
            .filter(|n| *n <= 262144)
            .and_then(|_| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|b| {
                b.base.valid()
                    && b.named.len() <= 12
                    && b.devices.len() <= 64
                    && (b.manual.is_empty() || b.named.contains_key(&b.manual))
                    && b.named.iter().all(|(k, v)| valid_name(k) && v.valid())
                    && b.devices.iter().all(|(d, k)| {
                        !d.is_empty()
                            && d.len() <= 1024
                            && !d.chars().any(char::is_control)
                            && b.named.contains_key(k)
                    })
            })
            .unwrap_or_else(|| Self {
                base: Profiles::read(directory),
                ..Self::default()
            });
        bank.selected = bank.manual.clone();
        bank
    }
    fn switch(&mut self, device: &str) {
        self.device = device.into();
        self.selected = self.devices.get(device).unwrap_or(&self.manual).clone();
        self.revision += 1;
    }
    fn current(&self) -> &Profiles {
        self.named.get(&self.selected).unwrap_or(&self.base)
    }
    pub fn active(&self) -> Equalizer {
        self.current().active()
    }
    pub fn publish(&self, error: &str) {
        state(
            json!({"eqProfiles":self.current(),"eqError":error,"eqBank":{
                "names":self.named.keys().collect::<Vec<_>>(),"selected":self.selected,
                "device":self.device,"bound":self.devices.get(&self.device),
                "revision":self.revision.to_string()
            }}),
        );
    }
    fn edit(&mut self, operation: &str, name: &str, profiles: Profiles) -> Result<(), String> {
        if !profiles.valid() {
            return Err("Проверь настройки эквалайзера".into());
        }
        *self.named.get_mut(&self.selected).unwrap_or(&mut self.base) = profiles;
        match operation {
            "edit" => return Ok(()),
            "new"
                if valid_name(name) && self.named.len() < 12 && !self.named.contains_key(name) =>
            {
                self.named.insert(name.into(), self.current().clone());
                self.selected = name.into();
            }
            "select" if name.is_empty() || self.named.contains_key(name) => {
                self.selected = name.into()
            }
            "remove" if !self.selected.is_empty() => {
                self.named.remove(&self.selected);
                self.devices.retain(|_, n| n != &self.selected);
                if self.manual == self.selected {
                    self.manual.clear();
                }
                self.selected.clear();
            }
            "link"
                if !self.device.is_empty()
                    && !self.selected.is_empty()
                    && (self.devices.len() < 64 || self.devices.contains_key(&self.device)) =>
            {
                self.devices
                    .insert(self.device.clone(), self.selected.clone());
                if self.manual == self.selected {
                    self.manual.clear();
                }
            }
            "unlink" if !self.device.is_empty() => {
                self.devices.remove(&self.device);
                self.selected = self.manual.clone();
            }
            _ => return Err("Не удалось изменить профиль".into()),
        }
        if matches!(operation, "new" | "select") && !self.devices.contains_key(&self.device) {
            self.manual = self.selected.clone();
        }
        self.revision += 1;
        Ok(())
    }
}

impl Backend {
    pub(super) async fn eq_output(&self, route: Option<&str>) {
        let mut current = self.eq_profiles.lock().await;
        if let Some(route) = route {
            current.route = route.into();
        }
        // Never replace an explicitly selected mpv device with the desktop default.
        let system = self.system_output.lock().unwrap().clone();
        let device = if current.route == "auto" && !system.is_empty() {
            format!("default:{system}")
        } else {
            current.route.clone()
        };
        if current.device == device {
            return;
        }
        let mut next = current.clone();
        next.switch(&device);
        match self.player.set_equalizer(next.active()).await {
            Ok(()) => {
                *current = next;
                current.publish("");
            }
            Err(error) => current.publish(&error),
        }
    }

    pub(super) async fn edit_eq(&self, args: &Value, intent: u64) -> Result<(), String> {
        let mut current = self.eq_profiles.lock().await;
        if self.eq_revision.load(Ordering::Acquire) != intent {
            return Ok(());
        }
        if args["revision"]
            .as_str()
            .and_then(|v| v.parse::<u64>().ok())
            != Some(current.revision)
        {
            current.publish("Профиль изменился");
            return Ok(());
        }
        let mut next = current.clone();
        let profiles = serde_json::from_value(args["profiles"].clone())
            .map_err(|_| "Проверь настройки эквалайзера")?;
        if let Err(e) = next.edit(
            args["operation"].as_str().unwrap_or_default(),
            args["name"].as_str().unwrap_or_default(),
            profiles,
        ) {
            current.publish(&e);
            return Ok(());
        }
        let data = serde_json::to_vec(&next).map_err(|_| "Ошибка сохранения эквалайзера")?;
        if data.len() > 262144 {
            current.publish("Ошибка сохранения эквалайзера");
            return Ok(());
        }
        if let Err(e) = self.player.set_equalizer(next.active()).await {
            current.publish(&e);
        } else if neisora_core::api::private_write(&self.directory.join("eq-profiles.json"), &data)
            .is_err()
        {
            let _ = self.player.set_equalizer(current.active()).await;
            current.publish("Ошибка сохранения эквалайзера");
        } else {
            *current = next;
            current.publish("");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_links_follow_hotplug_without_modifying_other_slots() {
        let mut b = Bank::default();
        b.switch("pulse/headphones");
        b.edit("new", "Studio", Profiles::default()).unwrap();
        let mut draft = b.current().clone();
        draft.slot = 1;
        let mut value = json!(draft.slots[1]);
        value["enabled"] = json!(true);
        draft.slots[1] = serde_json::from_value(value).unwrap();
        b.edit("link", "", draft).unwrap();
        b.switch("auto");
        assert!(json!(b.active())["enabled"] == false);
        b.switch("pulse/headphones");
        assert_eq!(json!(b.active())["enabled"], true);
        assert_eq!(b.current().slot, 1);
        assert!(b.edit("new", "Studio", b.current().clone()).is_err());
        b.edit("remove", "", b.current().clone()).unwrap();
        assert!(b.devices.is_empty() && json!(b.active())["enabled"] == false);
    }
}
