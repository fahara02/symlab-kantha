//! The speakers of one dictation: which key has which number, and what is known about each
//! number. A number once given to a key is never taken back or changed.

use std::collections::BTreeMap;

use crate::merge::piece::SpeakerKey;
use crate::model::turn::{SpeakerId, SpeakerInfo};

/// The most keys one dictation may hold: every role, enrolled voice and diarizer label seen.
pub const SPEAKER_KEYS_MAX: usize = 65_536;

/// The speaker numbers of one dictation.
#[derive(Clone, Debug, Default)]
pub(crate) struct Registry {
    by_key: BTreeMap<SpeakerKey, SpeakerId>,
    info: BTreeMap<SpeakerId, SpeakerInfo>,
    last: u32,
}

impl Registry {
    /// The number of a key, if it has one.
    pub(crate) fn id(&self, key: &SpeakerKey) -> Option<SpeakerId> {
        self.by_key.get(key).copied()
    }

    /// Gives `key` the number `id` (an existing speaker); false when the key already has one, or
    /// the registry is full.
    pub(crate) fn give(&mut self, key: &SpeakerKey, id: SpeakerId) -> bool {
        if self.by_key.contains_key(key) || self.by_key.len() >= SPEAKER_KEYS_MAX {
            return false;
        }
        let _none = self.by_key.insert(key.clone(), id);
        let info = self.info.entry(id).or_insert_with(|| SpeakerInfo {
            id,
            role: None,
            enrolled: None,
        });
        match key {
            SpeakerKey::Role(role) => {
                let _kept = info.role.get_or_insert_with(|| role.clone());
            }
            SpeakerKey::Enrolled(enrolled) => {
                let _kept = info.enrolled.get_or_insert_with(|| enrolled.clone());
            }
            SpeakerKey::Anonymous { .. } => {}
        }
        true
    }

    /// The number of `key`, giving it the next new number when it has none; none when the
    /// registry is full.
    pub(crate) fn id_or_new(&mut self, key: &SpeakerKey) -> Option<SpeakerId> {
        if let Some(id) = self.id(key) {
            return Some(id);
        }
        let id = SpeakerId(self.last.checked_add(1)?);
        if !self.give(key, id) {
            return None;
        }
        self.last = id.0;
        Some(id)
    }

    /// What is known about every speaker, by number.
    pub(crate) fn speakers(&self) -> Vec<SpeakerInfo> {
        self.info.values().cloned().collect()
    }

    /// What is known about one speaker.
    pub(crate) fn speaker(&self, id: SpeakerId) -> Option<SpeakerInfo> {
        self.info.get(&id).cloned()
    }
}
