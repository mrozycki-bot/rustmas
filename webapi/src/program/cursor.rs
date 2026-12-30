use std::collections::BTreeSet;

use webapi_model::playlists::Playlist;

use crate::random::SplitMix64;

/// Which entry of a playlist is next. A round plays every entry once; entries which fail aren't
/// tried again in the same round.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    /// The IDs of all entries, in the order of this round.
    order: Vec<u64>,
    index: usize,
    failed: BTreeSet<u64>,
    shuffle: bool,
}

fn ids(playlist: &Playlist) -> Vec<u64> {
    playlist.entries.iter().map(|entry| entry.id).collect()
}

impl Cursor {
    /// At the entry `first`, or at the first one of the round.
    pub fn new(playlist: &Playlist, first: Option<u64>, random: &mut SplitMix64) -> Self {
        let mut order = ids(playlist);
        if playlist.shuffle {
            random.shuffle(&mut order);
        }
        let mut index = first
            .and_then(|first| order.iter().position(|&id| id == first))
            .unwrap_or(0);
        if playlist.shuffle && index > 0 {
            order.swap(0, index);
            index = 0;
        }
        Self {
            order,
            index,
            failed: BTreeSet::new(),
            shuffle: playlist.shuffle,
        }
    }

    /// Continues a round after a restart. `None` if the entry `current` is gone.
    #[allow(dead_code)]
    pub fn restore(
        playlist: &Playlist,
        order: Vec<u64>,
        failed: BTreeSet<u64>,
        current: u64,
        random: &mut SplitMix64,
    ) -> Option<Self> {
        if !playlist.entries.iter().any(|entry| entry.id == current) {
            return None;
        }
        let Some(index) = order.iter().position(|&id| id == current) else {
            return Some(Self::new(playlist, Some(current), random));
        };
        let mut cursor = Self {
            order,
            index,
            failed,
            shuffle: playlist.shuffle,
        };
        cursor.update(playlist, random);
        Some(cursor)
    }

    /// The entry it is at. `None` if the playlist is empty.
    pub fn current(&self) -> Option<u64> {
        self.order.get(self.index).copied()
    }

    pub fn order(&self) -> &[u64] {
        &self.order
    }

    pub fn failed(&self) -> &BTreeSet<u64> {
        &self.failed
    }

    /// The current entry can't be played, so it is skipped until the next round.
    pub fn fail(&mut self) {
        self.failed.extend(self.current());
    }

    /// Goes to the next entry, in a new round after the last one. `None` if all have failed.
    pub fn next(&mut self, random: &mut SplitMix64) -> Option<u64> {
        let last = self.current();
        let rest = self.order.get(self.index + 1..).unwrap_or_default();
        if let Some(ahead) = rest.iter().position(|id| !self.failed.contains(id)) {
            self.index += ahead + 1;
            return self.current();
        }
        if self.all_failed() {
            return None;
        }
        self.failed.clear();
        self.index = 0;
        if self.shuffle {
            random.shuffle(&mut self.order);
            // Not the same one twice in a row.
            if self.order.len() > 1 && self.order.first().copied() == last {
                let other = 1 + random.below(self.order.len() - 1);
                self.order.swap(0, other);
            }
        }
        self.current()
    }

    /// Goes back to the previous entry, from the first one to the last one. `None` if all have
    /// failed.
    pub fn previous(&mut self) -> Option<u64> {
        let count = self.order.len();
        let back = (1..=count)
            .map(|steps| (self.index + count - steps) % count)
            .find(|&index| !self.failed.contains(&self.order[index]))?;
        self.index = back;
        self.current()
    }

    fn all_failed(&self) -> bool {
        self.order.iter().all(|id| self.failed.contains(id))
    }

    /// Follows a change of the playlist. If the current entry is gone, it is at the one which takes
    /// its place, and this returns `false`.
    pub fn update(&mut self, playlist: &Playlist, random: &mut SplitMix64) -> bool {
        let new = ids(playlist);
        let current = self.current();
        let remains = current.is_some_and(|id| new.contains(&id));
        // The first one after it which is still there takes its place.
        let successor = self
            .order
            .iter()
            .skip(self.index)
            .find(|id| new.contains(id))
            .copied();
        self.failed.retain(|id| new.contains(id));

        if !playlist.shuffle {
            self.order = new;
        } else if !self.shuffle {
            *self = Self {
                failed: std::mem::take(&mut self.failed),
                ..Self::new(playlist, successor, random)
            };
            return remains;
        } else {
            self.order.retain(|id| new.contains(id));
            let position = |order: &[u64], id| order.iter().position(|&other| Some(other) == id);
            let at = position(&self.order, successor).unwrap_or(0);
            for id in new {
                if !self.order.contains(&id) {
                    // Somewhere in the rest of the round.
                    let earliest = (at + 1).min(self.order.len());
                    let place = earliest + random.below(self.order.len() - earliest + 1);
                    self.order.insert(place, id);
                }
            }
        }
        self.shuffle = playlist.shuffle;
        self.index = self
            .order
            .iter()
            .position(|&id| Some(id) == successor)
            .unwrap_or(0);
        remains
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use webapi_model::playlists::PlaylistEntry;

    use super::*;

    fn playlist(ids: &[u64], shuffle: bool) -> Playlist {
        Playlist {
            id: 1,
            name: "Test".into(),
            shuffle,
            revision: 1,
            entries: ids
                .iter()
                .map(|&id| PlaylistEntry {
                    id,
                    animation_id: "test".into(),
                    values: HashMap::new(),
                    duration_seconds: 60,
                    available: true,
                })
                .collect(),
        }
    }

    fn random() -> SplitMix64 {
        SplitMix64::new(42)
    }

    #[test]
    fn it_loops_in_order_both_ways() {
        let mut random = random();
        let mut cursor = Cursor::new(&playlist(&[1, 2, 3], false), Some(2), &mut random);
        assert_eq!(cursor.current(), Some(2));
        let next: Vec<_> = (0..4).map(|_| cursor.next(&mut random).unwrap()).collect();
        assert_eq!(next, [3, 1, 2, 3]);
        let previous: Vec<_> = (0..4).map(|_| cursor.previous().unwrap()).collect();
        assert_eq!(previous, [2, 1, 3, 2]);
    }

    #[test]
    fn shuffling_plays_every_entry_once_per_round() {
        let mut random = random();
        let all: Vec<u64> = (1..=5).collect();
        let mut cursor = Cursor::new(&playlist(&all, true), Some(4), &mut random);
        assert_eq!(cursor.current(), Some(4));
        let mut played = vec![4];
        for _ in 1..100 * all.len() {
            played.push(cursor.next(&mut random).unwrap());
        }
        for round in played.chunks(all.len()) {
            let mut round = round.to_vec();
            round.sort();
            assert_eq!(round, all);
        }
        assert!(played.windows(2).all(|pair| pair[0] != pair[1]));
        assert_ne!(played[5..10], played[10..15]);
    }

    #[test]
    fn a_single_entry_repeats() {
        let mut random = random();
        for shuffle in [false, true] {
            let mut cursor = Cursor::new(&playlist(&[7], shuffle), None, &mut random);
            assert_eq!(cursor.next(&mut random), Some(7));
            assert_eq!(cursor.previous(), Some(7));
        }
    }

    #[test]
    fn failed_entries_wait_for_the_next_round() {
        let mut random = random();
        let mut cursor = Cursor::new(&playlist(&[1, 2, 3], false), None, &mut random);
        assert_eq!(cursor.next(&mut random), Some(2));
        cursor.fail();
        assert_eq!(cursor.next(&mut random), Some(3));
        // Not even when going back.
        assert_eq!(cursor.previous(), Some(1));
        assert_eq!(cursor.next(&mut random), Some(3));
        assert_eq!(cursor.next(&mut random), Some(1));
        assert_eq!(cursor.next(&mut random), Some(2));
    }

    #[test]
    fn it_gives_up_when_all_fail() {
        let mut random = random();
        for shuffle in [false, true] {
            let mut cursor = Cursor::new(&playlist(&[1, 2, 3], shuffle), Some(2), &mut random);
            let mut attempts = 0;
            loop {
                attempts += 1;
                cursor.fail();
                if cursor.next(&mut random).is_none() {
                    break;
                }
            }
            // The round it started in may have been incomplete.
            assert!((3..=6).contains(&attempts), "{attempts}");
            assert_eq!(cursor.previous(), None);
        }
        let mut empty = Cursor::new(&playlist(&[], false), None, &mut random);
        assert_eq!(empty.current(), None);
        assert_eq!(empty.next(&mut random), None);
        assert_eq!(empty.previous(), None);
    }

    #[test]
    fn it_follows_the_current_entry_when_the_playlist_changes() {
        let mut random = random();
        let mut cursor = Cursor::new(&playlist(&[1, 2, 3], false), Some(2), &mut random);
        assert!(cursor.update(&playlist(&[3, 4, 2, 1], false), &mut random));
        assert_eq!(cursor.current(), Some(2));
        assert_eq!(cursor.next(&mut random), Some(1));

        // Removed: the next one takes its place, after the last one the first.
        assert!(!cursor.update(&playlist(&[3, 4, 2], false), &mut random));
        assert_eq!(cursor.current(), Some(3));
        assert_eq!(cursor.next(&mut random), Some(4));
        assert!(!cursor.update(&playlist(&[3, 2], false), &mut random));
        assert_eq!(cursor.current(), Some(2));
        assert!(!cursor.update(&playlist(&[], false), &mut random));
        assert_eq!(cursor.current(), None);
    }

    #[test]
    fn a_round_in_random_order_survives_changes() {
        let mut random = random();
        let mut cursor = Cursor::new(&playlist(&[1, 2, 3, 4, 5], false), Some(3), &mut random);
        // Turned on: everything else is still to come.
        assert!(cursor.update(&playlist(&[1, 2, 3, 4, 5], true), &mut random));
        assert_eq!(cursor.current(), Some(3));
        let mut rest = cursor.order()[1..].to_vec();
        assert_eq!(rest.len(), 4);

        let second = cursor.next(&mut random).unwrap();
        // A new entry comes later in this round, and the others keep their order.
        assert!(cursor.update(&playlist(&[1, 2, 3, 4, 5, 6], true), &mut random));
        assert_eq!(cursor.current(), Some(second));
        let place = cursor.order().iter().position(|&id| id == 6).unwrap();
        assert!(place > 1);
        let old: Vec<_> = cursor
            .order()
            .iter()
            .copied()
            .filter(|&id| id != 6)
            .collect();
        assert_eq!(old[1..], rest);
        rest.remove(0);

        let without: Vec<_> = (1..=6).filter(|&id| id != second).collect();
        assert!(!cursor.update(&playlist(&without, true), &mut random));
        assert!(cursor.current() == Some(rest[0]) || cursor.current() == Some(6));

        // Turned off: goes on in the order of the list.
        let current = cursor.current().unwrap();
        assert!(cursor.update(&playlist(&without, false), &mut random));
        assert_eq!(cursor.current(), Some(current));
        assert_eq!(cursor.order(), without);
    }

    #[test]
    fn a_restored_round_goes_on() {
        let mut random = random();
        let list = playlist(&[1, 2, 3, 4], true);
        let mut cursor =
            Cursor::restore(&list, vec![3, 1, 4, 2], BTreeSet::from([4]), 1, &mut random).unwrap();
        assert_eq!(cursor.next(&mut random), Some(2));
        assert_eq!(
            Cursor::restore(&list, vec![3, 1], BTreeSet::new(), 9, &mut random),
            None
        );
        // An order which doesn't fit is replaced.
        let cursor = Cursor::restore(&list, vec![], BTreeSet::new(), 2, &mut random).unwrap();
        assert_eq!((cursor.current(), cursor.order().len()), (Some(2), 4));
    }
}
