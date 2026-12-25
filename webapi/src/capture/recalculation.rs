//! Finding the lights again in the pictures of a session. That takes minutes, so it runs in the
//! background: [`Recalculations`] knows which one is going on, and the rest is the work, which blocks.
//!
//! Everything is written next to what is there, and `session.json` last, which switches all views to
//! it together. Until then nothing has changed.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard},
};

use log::warn;
use rustmas_light_detection::{DETECTION_VERSION, Detection, RgbImage, decode_picture};
use tokio::sync::watch;
use webapi_model::capture::{CaptureRecalculation, CaptureView};

use super::{
    CaptureError, protocol, review,
    storage::{Attempt, Picture, Session, SessionId, Storage},
};

/// How far from the old detection a light may be found again for its rejection to stay, as a part of
/// the longer side of the pictures.
const SAME_PLACE: f64 = 0.01;

/// The one recalculation going on, and how the last one of every session failed. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct Recalculations(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    running: Option<Running>,
    failed: HashMap<SessionId, String>,
}

#[derive(Debug)]
struct Running {
    id: SessionId,
    done: usize,
    total: usize,
    cancelled: bool,
    /// Closed when it has ended.
    ended: watch::Receiver<()>,
}

impl Recalculations {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Only simple changes happen while locked.
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn status(&self, id: &SessionId) -> Option<CaptureRecalculation> {
        let state = self.lock();
        match &state.running {
            Some(running) if running.id == *id => Some(CaptureRecalculation::Running {
                done: running.done,
                total: running.total,
            }),
            _ => state
                .failed
                .get(id)
                .map(|reason| CaptureRecalculation::Failed {
                    reason: reason.clone(),
                }),
        }
    }

    pub fn is_running(&self, id: &SessionId) -> bool {
        matches!(&self.lock().running, Some(running) if running.id == *id)
    }

    /// Starts one, unless another one is going on.
    pub fn start(&self, id: &SessionId) -> Result<Run, CaptureError> {
        let mut state = self.lock();
        if let Some(running) = &state.running {
            return Err(CaptureError::Conflict(format!(
                "capture session {} is being recalculated, wait for that or cancel it",
                running.id
            )));
        }
        let (sender, ended) = watch::channel(());
        state.failed.remove(id);
        state.running = Some(Running {
            id: id.clone(),
            done: 0,
            total: 0,
            cancelled: false,
            ended,
        });
        Ok(Run {
            recalculations: self.clone(),
            id: id.clone(),
            _ended: sender,
        })
    }

    /// Cancels the one of a session, if there is one, and waits until it has ended.
    pub async fn cancel(&self, id: &SessionId) {
        let mut ended = match &mut self.lock().running {
            Some(running) if running.id == *id => {
                running.cancelled = true;
                running.ended.clone()
            }
            _ => return,
        };
        // Nothing is ever sent, so this returns when the sender is gone.
        let _ = ended.changed().await;
    }

    /// Forgets how the last one of a session failed.
    pub fn forget(&self, id: &SessionId) {
        self.lock().failed.remove(id);
    }
}

/// A recalculation which is going on. It has ended when this is dropped.
pub struct Run {
    recalculations: Recalculations,
    id: SessionId,
    /// Dropped after [`Run::drop`].
    _ended: watch::Sender<()>,
}

impl Run {
    pub fn is_cancelled(&self) -> bool {
        matches!(&self.recalculations.lock().running, Some(running) if running.cancelled)
    }

    pub fn set_total(&self, total: usize) {
        if let Some(running) = &mut self.recalculations.lock().running {
            running.total = total;
        }
    }

    /// Another pair of pictures is done.
    pub fn advance(&self) {
        if let Some(running) = &mut self.recalculations.lock().running {
            running.done += 1;
        }
    }

    pub fn fail(self, reason: String) {
        let mut state = self.recalculations.lock();
        state.failed.insert(self.id.clone(), reason);
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.recalculations.lock().running = None;
    }
}

/// What is found in the pictures of a session, and where it will be stored.
pub struct Work {
    storage: Storage,
    id: SessionId,
    session: Session,
    /// The new version of the latest completed attempt of every view which has pictures, still with
    /// the old rejections.
    attempts: BTreeMap<CaptureView, Attempt>,
}

/// What has been found so far. Lights are missing which have been skipped.
pub type Found = HashMap<(CaptureView, usize), Detection>;

impl Work {
    /// Fails unless every view is complete, and at least one has pictures.
    pub fn new(storage: Storage, id: SessionId, session: Session) -> Result<Self, CaptureError> {
        review::require_all_views(&session)?;
        let mut attempts = BTreeMap::new();
        for &view in session.kind.views() {
            let Some(attempt) = session.completed(view).filter(|a| !a.pictures_deleted) else {
                continue;
            };
            // As an interrupted one can leave them.
            storage.files(&id, view, attempt).remove_other_stages()?;
            let mut attempt = attempt.clone();
            attempt.csv = Some(storage.new_view_csv(&id, view, &attempt)?);
            attempt.detection_version = Some(DETECTION_VERSION);
            attempts.insert(view, attempt);
        }
        if attempts.is_empty() {
            return Err(CaptureError::Conflict(
                "the session has no pictures to find the lights in".into(),
            ));
        }
        Ok(Self {
            storage,
            id,
            session,
            attempts,
        })
    }

    /// The lights to find.
    pub fn lights(&self) -> Vec<(CaptureView, usize)> {
        let lights = |(&view, attempt): (&CaptureView, &Attempt)| {
            let skipped = attempt.skipped.clone();
            (0..self.session.light_count)
                .filter(move |light| !skipped.contains(light))
                .map(move |light| (view, light))
        };
        self.attempts.iter().flat_map(lights).collect()
    }

    /// Finds a light in its two pictures.
    pub fn find(&self, view: CaptureView, light: usize) -> Result<Detection, CaptureError> {
        let attempt = &self.attempts[&view];
        let files = self.storage.files(&self.id, view, attempt);
        let load = |picture: Picture, name: &str| -> Result<RgbImage, CaptureError> {
            let unusable = |reason: String| {
                CaptureError::Unprocessable(format!(
                    "the {name} picture of light {light} in the {view} view cannot be used: \
                     {reason}"
                ))
            };
            let (bytes, _) = files
                .load_picture(picture)
                .map_err(|e| unusable(e.to_string()))?;
            let picture = decode_picture(&bytes).map_err(|e| unusable(e.to_string()))?;
            if attempt.size != Some(picture.dimensions()) {
                return Err(unusable("it doesn't have the size of the others".into()));
            }
            Ok(picture)
        };
        let off = load(Picture::Off(light), "off")?;
        let on = load(Picture::On(light), "on")?;
        let (detection, stages) = protocol::find_light(off, on, self.session.debug_images)
            .map_err(|e| {
                CaptureError::Unprocessable(format!(
                    "the pictures of light {light} in the {view} view cannot be used: {e}"
                ))
            })?;
        protocol::save_stages(&files, light, stages)?;
        Ok(detection)
    }

    /// Removes what has been written, when it is not going to be used.
    pub fn discard(&self) {
        self.remove_stages(&self.session);
    }

    /// Makes what was found the detections of the session, and stores the new positions.
    pub fn finish(&self, found: &Found) -> Result<(), CaptureError> {
        let (storage, id) = (&self.storage, &self.id);
        let mut session = self.session.clone();
        let mut changed = false;
        for (&view, new) in &self.attempts {
            let new_detections: Vec<Detection> = (0..session.light_count)
                .map(|light| {
                    let found = found.get(&(view, light));
                    found
                        .cloned()
                        .unwrap_or(rustmas_light_detection::NOT_DETECTED)
                })
                .collect();
            let debug_images = session.debug_images;
            let Some(attempt) = session.completed_mut(view) else {
                continue;
            };
            // If the old ones can't be read, this repairs them.
            let old_detections = storage
                .files(id, view, attempt)
                .load_view_csv(new_detections.len())
                .map(|(_, detections)| detections)
                .inspect_err(|e| warn!("Capture session {id}: replacing detections: {e}"))
                .ok();
            let mut new = new.clone();
            judge(&mut new, old_detections.as_deref(), &new_detections);
            changed |= new.rejected != attempt.rejected
                || old_detections.as_ref() != Some(&new_detections);
            let files = storage.files(id, view, &new);
            files.save_view_csv(&new_detections)?;
            if debug_images {
                files.sync()?;
            }
            *attempt = new;
        }
        if changed {
            session.inputs_changed();
        }
        // Before anything changes, as this can fail.
        let positions = review::compute(storage, id, &session)?;
        storage.save(id, &session)?;
        if let Err(e) = storage.save_positions(id, &positions) {
            // If they have changed, they are computed again when they are needed.
            warn!("Capture session {id}: the positions are not stored: {e}");
        }
        self.remove_stages(&session);
        Ok(())
    }

    /// Removes the debug images which `session` doesn't use.
    fn remove_stages(&self, session: &Session) {
        for &view in self.attempts.keys() {
            if let Some(attempt) = session.completed(view) {
                let files = self.storage.files(&self.id, view, attempt);
                if let Err(e) = files.remove_other_stages() {
                    warn!("Capture session {}: {e}", self.id);
                }
            }
        }
    }
}

/// Keeps the rejection of a light which has been found in the same place again. One found somewhere
/// else is to be checked.
fn judge(attempt: &mut Attempt, old: Option<&[Detection]>, new: &[Detection]) {
    let (width, height) = attempt.size.unwrap_or_default();
    let near = SAME_PLACE * f64::from(width.max(height));
    let in_the_same_place = |light: usize| {
        old.is_some_and(|old| {
            let (old, new) = (&old[light], &new[light]);
            let distance = |axis: fn(&(usize, usize)) -> usize| {
                axis(&old.inner) as f64 - axis(&new.inner) as f64
            };
            // Without any confidence, the old one is no place at all.
            old.confidence > 0.0 && distance(|p| p.0).hypot(distance(|p| p.1)) <= near
        })
    };
    for light in std::mem::take(&mut attempt.rejected) {
        if !new[light].confident() {
            // Counts for nothing anyway.
        } else if in_the_same_place(light) {
            attempt.rejected.insert(light);
        } else {
            attempt.to_check.insert(light);
        }
    }
    attempt.to_check.retain(|&light| new[light].confident());
}

#[cfg(test)]
mod tests {
    use rustmas_light_detection::{NOT_DETECTED, WithConfidence};

    use super::*;

    #[test]
    fn a_rejection_stays_only_for_the_same_place() {
        let at = |x, y, confidence| WithConfidence {
            inner: (x, y),
            confidence,
        };
        let cases = [
            // Old, new, rejected, to check. 1 % of 1920 pixels are 19.2.
            (at(500, 500, 1.0), at(500, 500, 1.0), true, false),
            (at(500, 500, 1.0), at(519, 500, 0.4), true, false),
            (at(500, 500, 1.0), at(500, 481, 1.0), true, false),
            (at(500, 500, 1.0), at(520, 500, 1.0), false, true),
            (at(500, 500, 1.0), at(514, 486, 1.0), false, true),
            (at(500, 500, 0.1), at(501, 500, 1.0), true, false),
            // Not found now.
            (at(500, 500, 1.0), at(500, 500, 0.3), false, false),
            (at(500, 500, 1.0), NOT_DETECTED, false, false),
            // Not found before, so it is not in the corner.
            (NOT_DETECTED, at(3, 3, 1.0), false, true),
        ];
        let mut attempt = Attempt::new(1);
        attempt.size = Some((1080, 1920));
        attempt.rejected = (0..cases.len()).collect();
        let old: Vec<_> = cases.iter().map(|case| case.0.clone()).collect();
        let new: Vec<_> = cases.iter().map(|case| case.1.clone()).collect();

        let mut unknown = attempt.clone();
        judge(&mut attempt, Some(&old), &new);
        for (light, (.., rejected, to_check)) in cases.iter().enumerate() {
            assert_eq!(attempt.rejected.contains(&light), *rejected, "{light}");
            assert_eq!(attempt.to_check.contains(&light), *to_check, "{light}");
        }

        // Still not looked at when it happens again.
        let checked = attempt.to_check.clone();
        judge(&mut attempt, Some(&new), &new);
        assert_eq!(attempt.to_check, checked);
        judge(&mut attempt, Some(&new), &vec![NOT_DETECTED; new.len()]);
        assert!(attempt.to_check.is_empty() && attempt.rejected.is_empty());

        // The old detections can't be read.
        judge(&mut unknown, None, &new);
        assert!(unknown.rejected.is_empty());
        assert_eq!(unknown.to_check.len(), 7);
    }

    #[actix_web::test]
    async fn only_one_runs_and_cancelling_waits_for_its_end() {
        let recalculations = Recalculations::default();
        let [a, b] = ["1", "2"].map(|id| SessionId::parse(id).unwrap());
        let run = recalculations.start(&a).unwrap();
        assert!(recalculations.start(&a).is_err());
        assert!(recalculations.start(&b).is_err());
        run.set_total(5);
        run.advance();
        assert_eq!(
            recalculations.status(&a),
            Some(CaptureRecalculation::Running { done: 1, total: 5 })
        );
        assert_eq!(recalculations.status(&b), None);
        recalculations.cancel(&b).await;
        assert!(!run.is_cancelled());

        let cancelling = tokio::spawn({
            let (recalculations, a) = (recalculations.clone(), a.clone());
            async move { recalculations.cancel(&a).await }
        });
        while !run.is_cancelled() {
            tokio::task::yield_now().await;
        }
        assert!(!cancelling.is_finished());
        drop(run);
        cancelling.await.unwrap();
        assert_eq!(recalculations.status(&a), None);

        let run = recalculations.start(&a).unwrap();
        run.fail("reason".into());
        let failed = CaptureRecalculation::Failed {
            reason: "reason".into(),
        };
        assert_eq!(recalculations.status(&a), Some(failed));
        // Until the next one.
        drop(recalculations.start(&a).unwrap());
        assert_eq!(recalculations.status(&a), None);
    }
}
