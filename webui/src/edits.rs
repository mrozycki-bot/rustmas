//! The values of parameters as all clients share them, with the changes made here on top until
//! the shared values contain them, so that a control being used doesn't jump back.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gloo_timers::future::TimeoutFuture;
use rustmas_webapi_client::ParameterValue;

pub type Values = HashMap<String, ParameterValue>;

/// The animation or event source, and its parameter.
pub type Key = (String, String);

/// Changes by their numbers, which grow: a later change of a parameter replaces an earlier one.
pub type Sent = Vec<(Key, u64)>;

#[derive(Clone, Debug, PartialEq)]
struct Edit {
    value: ParameterValue,
    number: u64,
    /// The user let go of the control.
    finished: bool,
    /// The revision of the shared state which contains the change, once the backend answered.
    confirmed: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SharedValues {
    /// The latest revision of the shared state known here.
    revision: u64,
    /// By animation or event source.
    values: HashMap<String, Values>,
    edits: HashMap<Key, Edit>,
}

impl SharedValues {
    pub fn get(&self, owner: &str, id: &str) -> Option<&ParameterValue> {
        self.edits
            .get(&(owner.to_owned(), id.to_owned()))
            .map(|edit| &edit.value)
            .or_else(|| self.values.get(owner)?.get(id))
    }

    /// All values of `owner`, with the changes made here.
    pub fn all(&self, owner: &str) -> Values {
        let mut values = self.values.get(owner).cloned().unwrap_or_default();
        for ((edited, id), edit) in &self.edits {
            if edited == owner {
                values.insert(id.clone(), edit.value.clone());
            }
        }
        values
    }

    /// Whether there are changes which the shared values don't contain yet.
    pub fn edited(&self) -> bool {
        !self.edits.is_empty()
    }

    /// Takes over shared values. Changes of anything they don't contain are forgotten.
    pub fn replace(&mut self, values: HashMap<String, Values>) {
        self.edits
            .retain(|(owner, _), _| values.contains_key(owner));
        self.values = values;
    }

    /// Forgets the changes made here which the shared values don't contain.
    pub fn forget_edits(&mut self) {
        self.edits.clear();
    }

    /// The shared values are those of `revision`.
    pub fn advance(&mut self, revision: u64) {
        self.revision = revision;
        self.edits
            .retain(|_, e| !(e.finished && e.confirmed.is_some_and(|r| r <= revision)));
    }

    pub fn change(&mut self, key: Key, value: ParameterValue, number: u64, finished: bool) {
        self.edits.insert(
            key,
            Edit {
                value,
                number,
                finished,
                confirmed: None,
            },
        );
    }

    /// The backend made the changes. `revision` is `None` when the shared state isn't being
    /// received, so that nothing newer will come.
    pub fn confirm(&mut self, sent: &Sent, revision: Option<u64>) {
        for (key, number) in sent {
            let Some(edit) = self.edits.get_mut(key).filter(|e| e.number == *number) else {
                continue;
            };
            edit.confirmed = Some(revision.unwrap_or_default());
            if revision.is_none() {
                self.adopt(key);
            }
        }
        self.advance(self.revision);
    }

    /// The changes were refused.
    pub fn fail(&mut self, sent: &Sent) {
        for (key, number) in sent {
            if self.edits.get(key).is_some_and(|e| e.number == *number) {
                self.edits.remove(key);
            }
        }
    }

    /// Lets go of changes made a while ago, if the control wasn't used since: not every use of a
    /// control tells when it ends.
    pub fn expire(&mut self, sent: &Sent) {
        for (key, number) in sent {
            if let Some(edit) = self.edits.get_mut(key).filter(|e| e.number == *number) {
                edit.finished = true;
                if edit.confirmed.is_some() {
                    self.edits.remove(key);
                }
            }
        }
    }

    /// The shared state isn't received anymore. Its revisions may start again.
    pub fn disconnect(&mut self) {
        let confirmed: Vec<Key> = self
            .edits
            .iter()
            .filter(|(_, e)| e.confirmed.is_some())
            .map(|(key, _)| key.clone())
            .collect();
        for key in &confirmed {
            self.adopt(key);
        }
        self.revision = 0;
    }

    /// Makes a change part of the shared values.
    fn adopt(&mut self, key: &Key) {
        if let Some(edit) = self.edits.remove(key) {
            self.values
                .entry(key.0.clone())
                .or_default()
                .insert(key.1.clone(), edit.value);
        }
    }
}

/// Changes to send for one animation or event source.
pub struct Batch {
    pub owner: String,
    /// The entry of a playlist which played when the changes were made.
    pub entry: Option<u64>,
    pub values: Values,
    pub sent: Sent,
}

struct Waiting {
    value: ParameterValue,
    number: u64,
    entry: Option<u64>,
}

#[derive(Default)]
struct Queue {
    last_number: u64,
    waiting: HashMap<Key, Waiting>,
    sending: bool,
}

/// Changes waiting to be sent, one request at a time, so that they arrive in order and the last
/// one is never lost.
#[derive(Clone, Default)]
pub struct EditQueue(Rc<RefCell<Queue>>);

impl PartialEq for EditQueue {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl EditQueue {
    /// Returns the number of the change. `entry` is the entry of a playlist which plays.
    pub fn push(&self, key: Key, value: ParameterValue, entry: Option<u64>) -> u64 {
        let mut queue = self.0.borrow_mut();
        queue.last_number += 1;
        let number = queue.last_number;
        let waiting = Waiting {
            value,
            number,
            entry,
        };
        queue.waiting.insert(key, waiting);
        number
    }

    /// Whether the caller has to start sending: `false` if someone already does.
    pub fn start(&self) -> bool {
        !std::mem::replace(&mut self.0.borrow_mut().sending, true)
    }

    /// The next changes to send; `None` ends the sending.
    pub fn take(&self) -> Option<Batch> {
        let mut queue = self.0.borrow_mut();
        let first = queue.waiting.iter().next();
        let Some((owner, entry)) = first.map(|((owner, _), w)| (owner.clone(), w.entry)) else {
            queue.sending = false;
            return None;
        };
        let mut batch = Batch {
            owner,
            entry,
            values: Values::new(),
            sent: Sent::new(),
        };
        queue.waiting.retain(|key, waiting| {
            if key.0 != batch.owner || waiting.entry != entry {
                return true;
            }
            batch.values.insert(key.1.clone(), waiting.value.clone());
            batch.sent.push((key.clone(), waiting.number));
            false
        });
        Some(batch)
    }

    /// Waits until all changes are sent and answered.
    pub async fn flushed(&self) {
        while self.0.borrow().sending {
            TimeoutFuture::new(10).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> Key {
        ("animation".to_owned(), id.to_owned())
    }

    fn number(n: f64) -> ParameterValue {
        ParameterValue::Number(n)
    }

    fn shared(values: &[(&str, f64)]) -> HashMap<String, Values> {
        let values = values
            .iter()
            .map(|&(id, n)| (id.to_owned(), number(n)))
            .collect();
        HashMap::from([("animation".to_owned(), values)])
    }

    fn receive(values: &mut SharedValues, revision: u64, new: &[(&str, f64)]) {
        values.replace(shared(new));
        values.advance(revision);
    }

    fn get(values: &SharedValues, id: &str) -> Option<f64> {
        values.get("animation", id)?.number()
    }

    #[test]
    fn a_control_in_use_keeps_its_value() {
        let mut values = SharedValues::default();
        receive(&mut values, 1, &[("a", 1.0), ("b", 1.0)]);
        values.change(key("a"), number(2.0), 1, false);

        // Someone else changes both; the answer to our change comes later.
        receive(&mut values, 2, &[("a", 9.0), ("b", 9.0)]);
        values.confirm(&vec![(key("a"), 1)], Some(2));

        assert_eq!(get(&values, "a"), Some(2.0));
        assert_eq!(get(&values, "b"), Some(9.0));

        // Letting go: the shared value counts once it contains the last change.
        values.change(key("a"), number(3.0), 2, true);
        values.confirm(&vec![(key("a"), 2)], Some(3));
        assert_eq!(get(&values, "a"), Some(3.0));
        receive(&mut values, 4, &[("a", 5.0), ("b", 9.0)]);
        assert_eq!(get(&values, "a"), Some(5.0));
        assert!(!values.edited());
    }

    #[test]
    fn a_stale_state_does_not_undo_a_change() {
        let mut values = SharedValues::default();
        receive(&mut values, 1, &[("a", 1.0)]);
        values.change(key("a"), number(2.0), 1, true);
        values.confirm(&vec![(key("a"), 1)], Some(3));

        receive(&mut values, 2, &[("a", 1.0)]);
        assert_eq!(get(&values, "a"), Some(2.0));
        receive(&mut values, 3, &[("a", 2.0)]);
        assert!(!values.edited());
    }

    #[test]
    fn a_refused_change_is_undone_unless_there_is_a_newer_one() {
        let mut values = SharedValues::default();
        receive(&mut values, 1, &[("a", 1.0)]);
        values.change(key("a"), number(2.0), 1, false);
        values.change(key("a"), number(3.0), 2, true);
        values.fail(&vec![(key("a"), 1)]);
        assert_eq!(get(&values, "a"), Some(3.0));
        values.fail(&vec![(key("a"), 2)]);
        assert_eq!(get(&values, "a"), Some(1.0));
    }

    #[test]
    fn without_the_shared_state_confirmed_changes_stay() {
        let mut values = SharedValues::default();
        receive(&mut values, 7, &[("a", 1.0), ("b", 1.0)]);
        values.change(key("a"), number(2.0), 1, true);
        values.confirm(&vec![(key("a"), 1)], Some(8));
        values.disconnect();
        values.change(key("b"), number(2.0), 2, false);
        values.confirm(&vec![(key("b"), 2)], None);
        assert_eq!(
            (get(&values, "a"), get(&values, "b")),
            (Some(2.0), Some(2.0))
        );
        assert!(!values.edited());

        // The restarted backend counts from the beginning.
        receive(&mut values, 1, &[("a", 4.0), ("b", 4.0)]);
        assert_eq!(get(&values, "a"), Some(4.0));
    }

    #[test]
    fn an_abandoned_change_expires() {
        let mut values = SharedValues::default();
        receive(&mut values, 1, &[("a", 1.0)]);
        values.change(key("a"), number(2.0), 1, false);
        values.confirm(&vec![(key("a"), 1)], Some(2));
        receive(&mut values, 3, &[("a", 5.0)]);
        assert_eq!(get(&values, "a"), Some(2.0));
        values.expire(&vec![(key("a"), 1)]);
        assert_eq!(get(&values, "a"), Some(5.0));
    }

    #[test]
    fn another_animation_forgets_the_changes() {
        let mut values = SharedValues::default();
        receive(&mut values, 1, &[("a", 1.0)]);
        values.change(key("a"), number(2.0), 1, false);
        values.replace(HashMap::from([("other".to_owned(), Values::new())]));
        assert!(!values.edited());
    }

    #[test]
    fn the_queue_sends_the_last_value_of_each_parameter() {
        let queue = EditQueue::default();
        queue.push(key("a"), number(1.0), None);
        assert!(queue.start());
        assert!(!queue.start());
        queue.push(key("b"), number(1.0), None);
        let last = queue.push(key("a"), number(2.0), None);

        let batch = queue.take().unwrap();
        assert_eq!(batch.owner, "animation");
        assert_eq!(batch.values["a"], number(2.0));
        assert_eq!(batch.values["b"], number(1.0));
        assert!(batch.sent.contains(&(key("a"), last)));
        assert!(queue.take().is_none());
        assert!(queue.start());
    }
    #[test]
    fn changes_of_different_entries_are_sent_apart() {
        let queue = EditQueue::default();
        queue.push(key("a"), number(1.0), Some(1));
        queue.push(key("b"), number(2.0), Some(2));
        let mut batches = [queue.take().unwrap(), queue.take().unwrap()];
        batches.sort_by_key(|batch| batch.entry);
        assert_eq!(batches.each_ref().map(|b| b.entry), [Some(1), Some(2)]);
        assert_eq!(batches.map(|b| b.sent.len()), [1, 1]);
    }
}
