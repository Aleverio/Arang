//! Key sequence resolution.
//!
//! The kernel knows nothing about modes. It only knows named maps, an active
//! map and key sequences that resolve to named commands. Everything modal is
//! built in Lua on top of this.

use std::collections::BTreeMap;

/// A command invocation produced by a key binding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    pub args: Vec<String>,
}

impl Action {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: Vec::new(),
        }
    }

    pub fn with_args(name: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            name: name.into(),
            args,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The sequence is a prefix of something longer; wait for more keys.
    Pending,
    /// A binding completed.
    Action(Action),
    /// A shorter binding completed, but the latest key starts a new sequence.
    Replay(Action, String),
    /// Nothing is bound to this key.
    Unhandled(String),
}

#[derive(Debug, Default)]
pub struct Keymaps {
    maps: BTreeMap<String, BTreeMap<String, Action>>,
    active: String,
    pending: Vec<String>,
    exact: Option<Action>,
}

impl Keymaps {
    pub fn new() -> Self {
        Self {
            maps: BTreeMap::new(),
            active: "normal".to_string(),
            pending: Vec::new(),
            exact: None,
        }
    }

    pub fn active(&self) -> &str {
        &self.active
    }

    pub fn use_map(&mut self, name: &str) {
        if self.active != name {
            self.active = name.to_string();
        }
        self.clear_pending();
    }

    pub fn bind(&mut self, map: &str, lhs: &str, action: Action) -> bool {
        let Some(sequence) = normalize(lhs) else {
            return false;
        };
        self.maps
            .entry(map.to_string())
            .or_default()
            .insert(sequence, action);
        true
    }

    pub fn unbind(&mut self, map: &str, lhs: &str) -> bool {
        let Some(sequence) = normalize(lhs) else {
            return false;
        };
        self.maps
            .get_mut(map)
            .and_then(|bindings| bindings.remove(&sequence))
            .is_some()
    }

    pub fn clear_map(&mut self, map: &str) {
        self.maps.remove(map);
    }

    pub fn clear_all(&mut self) {
        self.maps.clear();
    }

    pub fn is_bound(&self, map: &str, lhs: &str) -> bool {
        normalize(lhs)
            .and_then(|sequence| self.maps.get(map).and_then(|m| m.get(&sequence)).cloned())
            .is_some()
    }

    pub fn pending(&self) -> String {
        self.pending.join(" ")
    }

    pub fn clear_pending(&mut self) {
        self.pending.clear();
        self.exact = None;
    }

    pub fn maps(&self) -> Vec<(String, Vec<(String, Action)>)> {
        self.maps
            .iter()
            .map(|(name, bindings)| {
                (
                    name.clone(),
                    bindings
                        .iter()
                        .map(|(lhs, action)| (lhs.clone(), action.clone()))
                        .collect(),
                )
            })
            .collect()
    }

    /// Feed one canonical key (e.g. `"C-s"`, `"g"`, `"Space"`).
    pub fn feed(&mut self, key: &str) -> Outcome {
        if !self.pending.is_empty() && key == "Esc" {
            self.clear_pending();
            return Outcome::Pending;
        }

        self.pending.push(key.to_string());
        let sequence = self.pending.join(" ");
        let bindings = self.maps.get(&self.active);
        let exact = bindings.and_then(|m| m.get(&sequence)).cloned();
        let has_longer = bindings.is_some_and(|m| {
            m.keys().any(|candidate| {
                candidate.len() > sequence.len()
                    && candidate.starts_with(&sequence)
                    && candidate.as_bytes().get(sequence.len()) == Some(&b' ')
            })
        });

        if let Some(action) = exact.clone() {
            if !has_longer {
                self.clear_pending();
                return Outcome::Action(action);
            }
            self.exact = Some(action);
            return Outcome::Pending;
        }

        if has_longer {
            return Outcome::Pending;
        }

        if let Some(action) = self.exact.take() {
            self.pending.clear();
            return Outcome::Replay(action, key.to_string());
        }

        self.pending.clear();
        Outcome::Unhandled(key.to_string())
    }
}

fn normalize(lhs: &str) -> Option<String> {
    let sequence = lhs.split_whitespace().collect::<Vec<_>>().join(" ");
    if sequence.is_empty() {
        None
    } else {
        Some(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> Keymaps {
        let mut keymaps = Keymaps::new();
        keymaps.bind("normal", "g g", Action::new("top"));
        keymaps.bind("normal", "g", Action::new("g"));
        keymaps.bind("normal", "d d", Action::new("delete_line"));
        keymaps.bind("normal", "i", Action::new("insert"));
        keymaps
    }

    #[test]
    fn single_key() {
        assert_eq!(keys().feed("i"), Outcome::Action(Action::new("insert")));
    }

    #[test]
    fn waits_for_longer_sequence() {
        let mut keymaps = keys();
        assert_eq!(keymaps.feed("g"), Outcome::Pending);
        assert_eq!(keymaps.pending(), "g");
        assert_eq!(keymaps.feed("g"), Outcome::Action(Action::new("top")));
        assert_eq!(keymaps.pending(), "");
    }

    #[test]
    fn replays_shorter_binding() {
        let mut keymaps = keys();
        assert_eq!(keymaps.feed("g"), Outcome::Pending);
        assert_eq!(
            keymaps.feed("x"),
            Outcome::Replay(Action::new("g"), "x".to_string())
        );
    }

    #[test]
    fn unhandled_key_clears_pending() {
        let mut keymaps = keys();
        assert_eq!(keymaps.feed("z"), Outcome::Unhandled("z".to_string()));
        assert_eq!(keymaps.pending(), "");
    }

    #[test]
    fn escape_cancels_pending() {
        let mut keymaps = keys();
        keymaps.feed("g");
        assert_eq!(keymaps.feed("Esc"), Outcome::Pending);
        assert_eq!(keymaps.pending(), "");
    }

    #[test]
    fn map_switching_clears_pending() {
        let mut keymaps = keys();
        keymaps.feed("g");
        keymaps.use_map("insert");
        assert_eq!(keymaps.pending(), "");
    }
}
