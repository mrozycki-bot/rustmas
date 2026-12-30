//! Changes of playlists, sent one after another: each is made to what the previous one resulted in, so
//! that quick clicks don't conflict with each other.

use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
};

use rustmas_webapi_client::playlists::{Playlist, ReplacePlaylistRequest};

/// What a change does to a playlist, whatever it looks like by then.
pub type Change = Box<dyn FnOnce(&mut ReplacePlaylistRequest)>;

/// The lengths of an entry to choose from.
const MINUTES: [u32; 12] = [1, 2, 3, 5, 10, 15, 20, 30, 45, 60, 90, 120];

#[derive(Default)]
struct Queue {
    latest: HashMap<u64, Playlist>,
    waiting: VecDeque<(u64, Change)>,
    sending: bool,
}

#[derive(Clone, Default)]
pub struct PlaylistEdits(Rc<RefCell<Queue>>);

impl PartialEq for PlaylistEdits {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl PlaylistEdits {
    /// What the backend answered.
    pub fn received(&self, playlist: &Playlist) {
        let mut queue = self.0.borrow_mut();
        let newer = queue
            .latest
            .get(&playlist.id)
            .is_some_and(|known| known.revision > playlist.revision);
        if !newer {
            queue.latest.insert(playlist.id, playlist.clone());
        }
    }

    /// Returns whether the caller has to start sending: `false` if someone already does.
    pub fn push(&self, playlist: u64, change: Change) -> bool {
        let mut queue = self.0.borrow_mut();
        queue.waiting.push_back((playlist, change));
        !std::mem::replace(&mut queue.sending, true)
    }

    /// The next request to send; `None` ends the sending. Changes which change nothing are left out.
    pub fn take(&self) -> Option<(u64, ReplacePlaylistRequest)> {
        let mut queue = self.0.borrow_mut();
        while let Some((id, change)) = queue.waiting.pop_front() {
            let Some(playlist) = queue.latest.get(&id) else {
                continue;
            };
            let before = playlist.to_request();
            let mut request = before.clone();
            change(&mut request);
            if request != before {
                return Some((id, request));
            }
        }
        queue.sending = false;
        None
    }

    /// Forgets the changes of a playlist which wait: they were meant for what it was.
    pub fn forget(&self, playlist: u64) {
        let mut queue = self.0.borrow_mut();
        queue.waiting.retain(|(id, _)| *id != playlist);
    }
}

/// Makes an entry shorter or longer by one step.
pub fn change_length(request: &mut ReplacePlaylistRequest, entry: u64, longer: bool) {
    let Some(entry) = request.entries.iter_mut().find(|e| e.id == Some(entry)) else {
        return;
    };
    let mut steps = MINUTES.iter().map(|minutes| minutes * 60);
    let current = entry.duration_seconds;
    let new = if longer {
        steps.find(|&step| step > current)
    } else {
        steps.rfind(|&step| step < current)
    };
    entry.duration_seconds = new.unwrap_or(current);
}

/// Swaps an entry with the one before or after it.
pub fn move_entry(request: &mut ReplacePlaylistRequest, entry: u64, down: bool) {
    let entries = &mut request.entries;
    let Some(from) = entries.iter().position(|e| e.id == Some(entry)) else {
        return;
    };
    let to = if down {
        Some(from + 1).filter(|&to| to < entries.len())
    } else {
        from.checked_sub(1)
    };
    if let Some(to) = to {
        entries.swap(from, to);
    }
}

#[cfg(test)]
mod tests {
    use rustmas_webapi_client::playlists::PlaylistEntry;

    use super::*;

    fn playlist(revision: u64) -> Playlist {
        let entry = |id| PlaylistEntry {
            id,
            animation_id: "animation".into(),
            values: HashMap::new(),
            duration_seconds: 90,
            available: true,
        };
        Playlist {
            id: 1,
            name: "Evening".into(),
            shuffle: false,
            revision,
            entries: vec![entry(1), entry(2)],
        }
    }

    fn ids(request: &ReplacePlaylistRequest) -> Vec<u64> {
        request.entries.iter().filter_map(|e| e.id).collect()
    }

    #[test]
    fn each_change_is_made_to_the_latest_playlist() {
        let edits = PlaylistEdits::default();
        edits.received(&playlist(3));
        assert!(edits.push(1, Box::new(|r| change_length(r, 1, true))));
        assert!(!edits.push(1, Box::new(|r| change_length(r, 1, true))));
        let (_, request) = edits.take().unwrap();
        assert_eq!(
            (request.revision, request.entries[0].duration_seconds),
            (3, 120)
        );

        let mut answer = playlist(4);
        answer.entries[0].duration_seconds = 120;
        edits.received(&answer);
        // A list which was requested before.
        edits.received(&playlist(3));
        let (_, request) = edits.take().unwrap();
        assert_eq!(
            (request.revision, request.entries[0].duration_seconds),
            (4, 180)
        );

        edits.push(1, Box::new(|r| r.shuffle = true));
        edits.forget(1);
        assert_eq!(edits.take(), None);
        assert!(edits.push(1, Box::new(|r| r.shuffle = false)));
        assert_eq!(edits.take(), None, "nothing changes");
    }

    #[test]
    fn lengths_go_in_steps() {
        let mut request = playlist(1).to_request();
        let mut change = |longer| {
            change_length(&mut request, 2, longer);
            request.entries[1].duration_seconds
        };
        assert_eq!([change(false), change(false)], [60, 60]);
        for _ in 0..20 {
            change(true);
        }
        assert_eq!(change(true), 7200);
    }

    #[test]
    fn entries_move_within_the_playlist() {
        let mut request = playlist(1).to_request();
        for (entry, down, expected) in [
            (1, false, [1, 2]),
            (1, true, [2, 1]),
            (1, true, [2, 1]),
            (3, true, [2, 1]),
        ] {
            move_entry(&mut request, entry, down);
            assert_eq!(ids(&request), expected);
        }
    }
}
