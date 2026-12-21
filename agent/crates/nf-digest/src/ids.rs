//! Stable short ids: `l3` names the same row on the next turn as long as the row stays.

use std::collections::HashMap;

/// Longest number an id gets before the memory starts over (keeps ids to three characters).
const MAX_NUMBER: u32 = 99;

/// Remembers which id each element got, so a rebuilt digest keeps citing the same ids.
#[derive(Debug, Clone, Default)]
pub struct IdMemory {
    app: String,
    map: HashMap<String, String>,
    next: HashMap<char, u32>,
}

impl IdMemory {
    /// Forget everything when the front app changed (ids of another app mean nothing).
    pub fn for_app(&mut self, app: &str) {
        if self.app != app {
            self.app = app.to_string();
            self.map.clear();
            self.next.clear();
        }
    }

    /// Number of remembered elements.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether nothing is remembered.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The id of an element with `key` (role, label, occurrence): the remembered one, else the
    /// next free number of `prefix`.
    pub fn id_for(&mut self, prefix: char, key: &str) -> String {
        let full = format!("{prefix}|{key}");
        if let Some(id) = self.map.get(&full) {
            return id.clone();
        }
        let n = self.next.entry(prefix).or_insert(0);
        *n += 1;
        if *n > MAX_NUMBER {
            // Too many distinct elements seen: start the numbering over. The ids already given
            // out in this build stay unique because the map is cleared before any is reused.
            self.map.clear();
            *n = 1;
        }
        let id = format!("{prefix}{n}");
        self.map.insert(full, id.clone());
        id
    }
}

/// One cited element: the id the planner sees and what it means now.
#[derive(Debug, Clone, PartialEq)]
pub struct IdEntry {
    /// The short id (`l3`, `b1`, `t2`).
    pub id: String,
    /// The executor ref of the tree the digest was built from (`e41`).
    pub r#ref: String,
    /// Role without the `AX` prefix.
    pub role: String,
    /// Label.
    pub label: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_keeps_its_id_and_new_ones_count_on() {
        let mut m = IdMemory::default();
        m.for_app("Slack");
        assert_eq!(m.id_for('l', "Link|general|0"), "l1");
        assert_eq!(m.id_for('l', "Link|design|0"), "l2");
        assert_eq!(m.id_for('l', "Link|general|0"), "l1");
        assert_eq!(m.id_for('l', "Link|random|0"), "l3");
        assert_eq!(m.id_for('b', "Button|send|0"), "b1");
    }

    #[test]
    fn another_app_starts_fresh() {
        let mut m = IdMemory::default();
        m.for_app("Slack");
        m.id_for('l', "a");
        m.id_for('l', "b");
        m.for_app("Slack");
        assert_eq!(m.len(), 2);
        m.for_app("Notes");
        assert!(m.is_empty());
        assert_eq!(m.id_for('l', "z"), "l1");
    }

    #[test]
    fn numbers_stay_short() {
        let mut m = IdMemory::default();
        for i in 0..150 {
            let id = m.id_for('l', &format!("row{i}"));
            assert!(id.len() <= 3, "{id}");
        }
    }
}
