//! Single owner for playback order, selection and transition generations.
//!
//! UI shells send intents here and execute returned playback/network requests.
//! The owner deliberately distinguishes explicit Skip from natural EOF: only a
//! user skip carries a YouTube radio-refresh signal.

use neisora_core::{
    model::{Item, Queue},
    queue as queue_ops,
};
use std::{hash::BuildHasher, sync::Mutex};

const RADIO_HISTORY: usize = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvanceReason {
    ExplicitSkip,
    NaturalEof,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlayReason {
    Selection,
    ExplicitSkip,
    NaturalEof,
    Repeat,
}

#[derive(Clone, Debug)]
pub struct SkipSignal {
    pub video_id: String,
    pub queue_position: u64,
    pub endpoint: serde_json::Value,
    pub context: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct PlaybackRequest {
    pub item: Item,
    pub index: usize,
    pub generation: u64,
    pub automatic: bool,
    pub reason: PlayReason,
    pub radio_skip: Option<SkipSignal>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContinuationToken {
    pub queue_generation: u64,
    pub playback_generation: u64,
    pub continuation_generation: u64,
    pub endpoint: serde_json::Value,
    pub reason: AdvanceReason,
    pub repeat: RepeatMode,
}

#[derive(Clone, Debug)]
pub enum QueueAction {
    Play(Box<PlaybackRequest>),
    LoadContinuation(ContinuationToken),
    Finished,
}

#[derive(Clone, Debug)]
pub struct QueueSnapshot {
    pub queue: Option<Queue>,
    pub index: usize,
    pub queue_generation: u64,
    pub playback_generation: u64,
    pub player_generation: Option<u64>,
}

#[derive(Default)]
struct State {
    queue: Option<Queue>,
    index: usize,
    queue_generation: u64,
    playback_generation: u64,
    continuation_generation: u64,
    player_generation: Option<u64>,
}

/// Framework-neutral queue owner used by native desktop shells.
#[derive(Default)]
pub struct QueueOwner {
    state: Mutex<State>,
}

impl QueueOwner {
    pub fn snapshot(&self) -> QueueSnapshot {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        QueueSnapshot {
            queue: state.queue.clone(),
            index: state.index,
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            player_generation: state.player_generation,
        }
    }

    /// Drop the active queue and invalidate every request derived from it.
    pub fn clear(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.queue = None;
        state.index = 0;
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.playback_generation = state.playback_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        state.player_generation = None;
    }

    /// Associate an accepted Player command with the active queue generation.
    /// Late EOF events from an earlier engine entry are ignored.
    pub fn bind_player_generation(&self, playback_generation: u64, player_generation: u64) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.playback_generation != playback_generation {
            return false;
        }
        state.player_generation = Some(player_generation);
        true
    }

    /// Replace the current queue and start its selected occurrence.
    pub fn replace(&self, queue: Queue) -> Option<PlaybackRequest> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        replace_locked(&mut state, queue)
    }

    /// Replace a queue only if an async refresh still belongs to the snapshot it
    /// started from. This prevents a late radio hydrate from replacing a newer
    /// user selection.
    pub fn replace_if_current(
        &self,
        queue_generation: u64,
        playback_generation: u64,
        queue: Queue,
    ) -> Option<PlaybackRequest> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation
            || state.playback_generation != playback_generation
        {
            return None;
        }
        replace_locked(&mut state, queue)
    }

    pub fn select(&self, index: usize) -> Option<PlaybackRequest> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let queue = state.queue.as_ref()?;
        if index >= queue.items.len() {
            return None;
        }
        let old_occurrences: Vec<_> = queue
            .items
            .iter()
            .map(|item| (item.id.clone(), item.queue_key.clone()))
            .collect();
        state.index = index;
        let (queue, index) = queue_ops::compact_queue(state.queue.take()?, index, RADIO_HISTORY);
        state.queue = Some(queue_ops::normalize_radio(queue, index));
        state.index = index;
        let new_occurrences: Vec<_> = state
            .queue
            .as_ref()
            .unwrap()
            .items
            .iter()
            .map(|item| (item.id.clone(), item.queue_key.clone()))
            .collect();
        if new_occurrences != old_occurrences {
            state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
            state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        }
        Some(begin_play(&mut state, PlayReason::Selection, false, None))
    }

    pub fn advance(&self, reason: AdvanceReason, repeat: RepeatMode) -> QueueAction {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        advance_state(&mut state, reason, repeat)
    }

    pub fn advance_from_player(&self, player_generation: u64, repeat: RepeatMode) -> QueueAction {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.player_generation != Some(player_generation) {
            return QueueAction::Finished;
        }
        advance_state(&mut state, AdvanceReason::NaturalEof, repeat)
    }

    /// Append a provider continuation only if the request still belongs to the
    /// same queue and active playback generation. Returns true on application.
    pub fn apply_continuation(&self, token: ContinuationToken, page: Queue) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != token.queue_generation
            || state.playback_generation != token.playback_generation
            || state.continuation_generation != token.continuation_generation
        {
            return false;
        }
        let Some(queue) = state.queue.as_mut() else {
            return false;
        };
        if queue.continuation.as_ref() != Some(&token.endpoint) {
            return false;
        }
        append_continuation(queue, &page);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }

    pub fn advance_after_continuation(&self, token: &ContinuationToken) -> QueueAction {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != token.queue_generation
            || state.playback_generation != token.playback_generation
            || state.continuation_generation != token.continuation_generation.wrapping_add(1)
        {
            return QueueAction::Finished;
        }
        advance_state(&mut state, token.reason, token.repeat)
    }

    /// Get the current finite-queue continuation without advancing playback.
    pub fn shuffle_continuation(&self) -> Option<ContinuationToken> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let queue = state.queue.as_ref()?;
        if queue.dynamic || state.index >= queue.items.len() {
            return None;
        }
        Some(ContinuationToken {
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            continuation_generation: state.continuation_generation,
            endpoint: queue.continuation.clone()?,
            reason: AdvanceReason::NaturalEof,
            repeat: RepeatMode::Off,
        })
    }

    /// Append a queue page for finite-queue shuffle, while rejecting replies
    /// made stale by playback, queue edits or another continuation request.
    pub fn apply_shuffle_continuation(&self, token: ContinuationToken, page: Queue) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != token.queue_generation
            || state.playback_generation != token.playback_generation
            || state.continuation_generation != token.continuation_generation
        {
            return false;
        }
        let Some(queue) = state.queue.as_mut() else {
            return false;
        };
        if queue.dynamic || queue.continuation.as_ref() != Some(&token.endpoint) {
            return false;
        }
        append_continuation(queue, &page);
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }

    /// Shuffle only the unplayed tail of a complete finite queue. The current
    /// occurrence and intentional duplicate entries remain in place.
    pub fn shuffle(&self) -> bool {
        let snapshot = self.snapshot();
        self.shuffle_if_current(snapshot.queue_generation, snapshot.playback_generation)
    }

    pub fn shuffle_if_current(&self, queue_generation: u64, playback_generation: u64) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation
            || state.playback_generation != playback_generation
        {
            return false;
        }
        let Some(queue) = state.queue.as_ref() else {
            return false;
        };
        if queue.dynamic || queue.continuation.is_some() || state.index >= queue.items.len() {
            return false;
        }
        let random = std::collections::hash_map::RandomState::new();
        let mut nonce = 0_u64;
        let updated = queue_ops::shuffle_queue(queue, state.index, |upper| {
            nonce = nonce.wrapping_add(1);
            let width = upper as u128 + 1;
            ((random.hash_one(nonce) as u128 * width) >> 64) as usize
        });
        state.queue = Some(updated);
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }

    pub fn apply_radio_context(&self, queue_generation: u64, context: &serde_json::Value) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation {
            return false;
        }
        let Some(queue) = state.queue.as_mut() else {
            return false;
        };
        if let (Some(current), Some(updated)) = (queue.context.as_object_mut(), context.as_object())
        {
            current.extend(updated.clone());
        }
        true
    }

    pub fn insert(&self, item: Item, next: bool, queue_key: String) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(queue) = state.queue.as_ref() else {
            return false;
        };
        state.queue = Some(queue_ops::insert_queued(
            queue,
            state.index,
            item,
            next,
            queue_key,
        ));
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        true
    }

    pub fn remove_many(&self, positions: &[usize]) {
        self.remove_many_if_current(self.snapshot().queue_generation, positions);
    }

    pub fn remove_many_if_current(&self, generation: u64, positions: &[usize]) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != generation {
            return false;
        }
        let Some(queue) = state.queue.take() else {
            return false;
        };
        let old_len = queue.items.len();
        let (queue, index) = queue_ops::remove_many_queued(&queue, state.index, positions);
        let changed = queue.items.len() != old_len;
        if changed {
            state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
            state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        }
        state.queue = Some(queue);
        state.index = index;
        changed
    }

    /// Reorder an upcoming occurrence only when the displayed queue snapshot is
    /// still current. The shared transformation marks it as a manual occurrence
    /// and keeps its provider endpoint and queue identity intact.
    pub fn move_queued_if_current(&self, queue_generation: u64, from: usize, to: usize) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation {
            return false;
        }
        let Some(queue) = state.queue.as_ref() else {
            return false;
        };
        if from <= state.index
            || to <= state.index
            || from >= queue.items.len()
            || to >= queue.items.len()
            || from == to
        {
            return false;
        }
        let next_generation = state.queue_generation.wrapping_add(1).max(1);
        state.queue = Some(queue_ops::move_queued(
            queue,
            state.index,
            from,
            to,
            format!("native-move-{next_generation}-{from}"),
        ));
        state.queue_generation = next_generation;
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }

    /// Clear every upcoming item and its continuation without changing the
    /// active track. Returns the prior queue snapshot for a generation-bound undo.
    pub fn clear_following_if_current(
        &self,
        queue_generation: u64,
        playback_generation: u64,
    ) -> Option<QueueSnapshot> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation
            || state.playback_generation != playback_generation
        {
            return None;
        }
        let queue = state.queue.as_ref()?;
        if state.index >= queue.items.len()
            || (state.index + 1 >= queue.items.len() && queue.continuation.is_none())
        {
            return None;
        }
        let previous = QueueSnapshot {
            queue: Some(queue.clone()),
            index: state.index,
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            player_generation: state.player_generation,
        };
        let mut updated = queue.clone();
        updated.items.truncate(state.index + 1);
        updated.continuation = None;
        updated.dynamic = false;
        updated.shuffled = false;
        updated.context = serde_json::json!({"manual": true});
        state.queue = Some(updated);
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        Some(previous)
    }

    /// Restore a just-cleared tail only while neither the queue nor active
    /// playback has changed since the clear operation.
    pub fn restore_queue_if_current(
        &self,
        queue_generation: u64,
        playback_generation: u64,
        previous: QueueSnapshot,
    ) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queue_generation != queue_generation
            || state.playback_generation != playback_generation
            || previous.playback_generation != playback_generation
        {
            return false;
        }
        let Some(queue) = previous.queue else {
            return false;
        };
        if previous.index >= queue.items.len()
            || state
                .queue
                .as_ref()
                .and_then(|current| current.items.get(state.index))
                .map(|item| &item.id)
                != queue.items.get(previous.index).map(|item| &item.id)
        {
            return false;
        }
        state.queue = Some(queue);
        state.index = previous.index;
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }
}

fn replace_locked(state: &mut State, mut queue: Queue) -> Option<PlaybackRequest> {
    if queue.items.is_empty() {
        return None;
    }
    let index = queue.selected.min(queue.items.len() - 1);
    queue.items = queue_ops::positioned(&queue.items, 0);
    queue = queue_ops::normalize_radio(queue, index);
    queue.selected = index;
    state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
    state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
    state.queue = Some(queue);
    state.index = index;
    Some(begin_play(state, PlayReason::Selection, false, None))
}

fn advance_state(state: &mut State, reason: AdvanceReason, repeat: RepeatMode) -> QueueAction {
    let Some(queue) = state.queue.as_ref() else {
        return QueueAction::Finished;
    };
    if queue.items.is_empty() || state.index >= queue.items.len() {
        return QueueAction::Finished;
    }

    if reason == AdvanceReason::NaturalEof && repeat == RepeatMode::One {
        return QueueAction::Play(Box::new(begin_play(state, PlayReason::Repeat, true, None)));
    }

    let next = if state.index + 1 < queue.items.len() {
        Some(state.index + 1)
    } else if queue.continuation.is_some() {
        return QueueAction::LoadContinuation(ContinuationToken {
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            continuation_generation: state.continuation_generation,
            endpoint: queue.continuation.clone().expect("checked above"),
            reason,
            repeat,
        });
    } else if repeat == RepeatMode::All && !queue.dynamic {
        Some(0)
    } else {
        None
    };
    let Some(next) = next else {
        return QueueAction::Finished;
    };

    let radio_skip = (reason == AdvanceReason::ExplicitSkip)
        .then(|| skip_signal(queue, state.index))
        .flatten();
    state.index = next;
    let play_reason = match reason {
        AdvanceReason::ExplicitSkip => PlayReason::ExplicitSkip,
        AdvanceReason::NaturalEof => PlayReason::NaturalEof,
    };
    QueueAction::Play(Box::new(begin_play(
        state,
        play_reason,
        reason == AdvanceReason::NaturalEof,
        radio_skip,
    )))
}

fn begin_play(
    state: &mut State,
    reason: PlayReason,
    automatic: bool,
    radio_skip: Option<SkipSignal>,
) -> PlaybackRequest {
    state.playback_generation = state.playback_generation.wrapping_add(1).max(1);
    state.player_generation = None;
    let queue = state.queue.as_mut().expect("queue exists before playback");
    queue.selected = state.index;
    PlaybackRequest {
        item: queue.items[state.index].clone(),
        index: state.index,
        generation: state.playback_generation,
        automatic,
        reason,
        radio_skip,
    }
}

fn skip_signal(queue: &Queue, index: usize) -> Option<SkipSignal> {
    let item = queue.items.get(index)?;
    if !queue.dynamic || item.manual || item.source.as_deref() == Some("local") {
        return None;
    }
    Some(SkipSignal {
        video_id: item.id.clone(),
        queue_position: queue_ops::queue_position(item, index as u64),
        endpoint: item.endpoint.clone(),
        context: queue.context.clone(),
    })
}

fn append_continuation(queue: &mut Queue, page: &Queue) {
    let last_server = queue
        .items
        .iter()
        .enumerate()
        .rev()
        .find(|(_, item)| !item.manual && item.source.as_deref() != Some("local"));
    let tail = if let Some((_, last)) = last_server {
        let overlap = page.items.iter().rposition(|item| item.id == last.id);
        overlap.map_or_else(
            || page.items.clone(),
            |index| page.items[index + 1..].to_vec(),
        )
    } else {
        page.items.clone()
    };
    let mut blocked = queue.excluded.clone();
    blocked.extend(
        queue
            .items
            .iter()
            .filter(|item| item.manual || item.source.as_deref() == Some("local"))
            .map(|item| item.id.clone()),
    );
    let additions = if queue.dynamic {
        blocked.extend(queue.items.iter().map(|item| item.id.clone()));
        queue_ops::radio_recommendations(&tail, &blocked)
    } else {
        tail.into_iter()
            .filter(|item| !blocked.iter().any(|id| id == &item.id))
            .collect()
    };
    let repeated = queue.continuation == page.continuation;
    let additions = if queue.dynamic {
        let (last_index, last) = last_server.unwrap_or((
            queue.items.len().saturating_sub(1),
            &queue.items[queue.items.len().saturating_sub(1)],
        ));
        let first_position = queue_ops::queue_position(last, last_index as u64).saturating_add(1);
        let first_id = queue_ops::queue_item_id(last).saturating_add(1);
        queue_ops::radio_tail(&additions, first_position, first_id)
    } else {
        let first = queue.items.len() as u64;
        queue_ops::positioned(&additions, first)
    };
    queue.items.extend(additions.iter().cloned());
    if repeated && additions.is_empty() {
        queue.continuation = None;
    } else {
        queue.continuation = page.continuation.clone();
    }
    if let (Some(current), Some(updated)) =
        (queue.context.as_object_mut(), page.context.as_object())
    {
        current.extend(updated.clone());
    }
    queue.update_section = page.update_section.clone();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, position: u64) -> Item {
        Item {
            source: None,
            album: None,
            available: None,
            local_revision: None,
            liked: None,
            set_video_id: None,
            is_music_video: false,
            manual: false,
            queue_key: None,
            shuffle_order: None,
            queue_position: None,
            id: id.into(),
            title: id.into(),
            subtitle: String::new(),
            image: String::new(),
            kind: "song".into(),
            endpoint: json!({"watchEndpoint":{"videoId":id,"index":position}}),
            play: None,
            duration: String::new(),
            selected: false,
        }
    }

    fn queue(items: Vec<Item>, selected: usize, dynamic: bool, continuation: bool) -> Queue {
        Queue {
            update_section: None,
            title: "test".into(),
            items,
            continuation: continuation.then(|| json!({"continuation":"next-page"})),
            context: json!({"playlistId":"RDmix","queueContextParams":"session"}),
            selected,
            dynamic,
            shuffled: false,
            excluded: Vec::new(),
        }
    }

    #[test]
    fn moving_upcoming_queue_occurrence_preserves_current_and_rejects_stale_rows() {
        let owner = QueueOwner::default();
        owner.replace(queue(
            vec![item("a", 0), item("b", 1), item("c", 2), item("d", 3)],
            1,
            false,
            false,
        ));
        let before = owner.snapshot();
        let moved_endpoint = before.queue.as_ref().unwrap().items[3].endpoint.clone();

        assert!(owner.move_queued_if_current(before.queue_generation, 3, 2));
        let after = owner.snapshot();
        let queue = after.queue.unwrap();
        assert_eq!(after.index, 1);
        assert_eq!(queue.items[after.index].id, "b");
        assert_eq!(queue.items[2].id, "d");
        assert_eq!(queue.items[2].endpoint, moved_endpoint);
        assert!(queue.items[2].manual);
        assert!(!owner.move_queued_if_current(before.queue_generation, 2, 3));
    }

    #[test]
    fn clearing_following_queue_can_be_undone_only_before_another_edit() {
        let owner = QueueOwner::default();
        owner.replace(queue(
            vec![item("a", 0), item("b", 1), item("c", 2)],
            0,
            true,
            true,
        ));
        let before = owner.snapshot();
        let previous = owner
            .clear_following_if_current(before.queue_generation, before.playback_generation)
            .unwrap();
        let cleared = owner.snapshot();
        let cleared_queue = cleared.queue.as_ref().unwrap();
        assert_eq!(cleared_queue.items.len(), 1);
        assert!(!cleared_queue.dynamic);
        assert!(cleared_queue.continuation.is_none());
        assert_eq!(cleared_queue.context, serde_json::json!({"manual": true}));

        assert!(owner.restore_queue_if_current(
            cleared.queue_generation,
            cleared.playback_generation,
            previous.clone(),
        ));
        let restored = owner.snapshot();
        let restored_queue = restored.queue.unwrap();
        assert_eq!(restored_queue.items.len(), 3);
        assert!(restored_queue.dynamic);
        assert!(restored_queue.continuation.is_some());

        let previous = owner
            .clear_following_if_current(restored.queue_generation, restored.playback_generation)
            .unwrap();
        let after_clear = owner.snapshot();
        assert!(owner.insert(item("manual", 3), false, "manual-1".into()));
        let after_edit = owner.snapshot();
        assert!(!owner.restore_queue_if_current(
            after_clear.queue_generation,
            after_clear.playback_generation,
            previous,
        ));
        assert_eq!(
            owner.snapshot().queue_generation,
            after_edit.queue_generation
        );
    }

    #[test]
    fn clear_drops_queue_and_invalidates_late_continuations_and_player_events() {
        let owner = QueueOwner::default();
        let request = owner
            .replace(queue(vec![item("a", 0), item("b", 1)], 0, true, true))
            .unwrap();
        assert!(owner.bind_player_generation(request.generation, 17));
        let before = owner.snapshot();

        owner.clear();

        let after = owner.snapshot();
        assert!(after.queue.is_none());
        assert_eq!(after.index, 0);
        assert!(after.queue_generation > before.queue_generation);
        assert!(after.playback_generation > before.playback_generation);
        assert_eq!(after.player_generation, None);
        assert!(owner
            .replace_if_current(
                before.queue_generation,
                before.playback_generation,
                queue(vec![item("late", 2)], 0, false, false)
            )
            .is_none());
        assert!(matches!(
            owner.advance(AdvanceReason::NaturalEof, RepeatMode::Off),
            QueueAction::Finished
        ));
    }

    #[test]
    fn explicit_skip_and_natural_eof_have_different_radio_effects() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 8), item("b", 9)], 0, true, false))
            .unwrap();
        let explicit = owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::One);
        let QueueAction::Play(explicit) = explicit else {
            panic!("expected next track")
        };
        assert_eq!(explicit.item.id, "b");
        assert_eq!(explicit.reason, PlayReason::ExplicitSkip);
        assert!(!explicit.automatic);
        assert_eq!(explicit.radio_skip.as_ref().unwrap().video_id, "a");
        assert_eq!(explicit.radio_skip.as_ref().unwrap().queue_position, 8);

        let ended = owner.advance(AdvanceReason::NaturalEof, RepeatMode::One);
        let QueueAction::Play(ended) = ended else {
            panic!("repeat-one should replay")
        };
        assert_eq!(ended.item.id, "b");
        assert_eq!(ended.reason, PlayReason::Repeat);
        assert!(ended.automatic);
        assert!(ended.radio_skip.is_none());
    }

    #[test]
    fn skip_of_manual_and_local_entries_never_reports_a_radio_skip() {
        let mut manual = item("a", 0);
        manual.manual = true;
        let local = Item {
            source: Some("local".into()),
            ..item("local:abc", 1)
        };
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![manual, local], 0, true, false))
            .unwrap();
        let QueueAction::Play(request) =
            owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::Off)
        else {
            panic!("expected playback")
        };
        assert!(request.radio_skip.is_none());
    }

    #[test]
    fn manual_enqueue_keeps_repeated_tracks_as_distinct_queue_occurrences() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("same-video", 0)], 0, true, false));
        let original_generation = owner.snapshot().queue_generation;
        assert!(owner.insert(item("same-video", 1), false, "repeat-2".into()));
        let inserted = owner.snapshot();
        let items = &inserted.queue.as_ref().unwrap().items;
        assert_eq!(items.len(), 2);
        assert_ne!(items[0].queue_key, items[1].queue_key);
        assert_eq!(items[1].queue_key.as_deref(), Some("repeat-2"));
        assert!(items[1].manual);
        assert_ne!(inserted.queue_generation, original_generation);

        owner.remove_many(&[1]);
        let after_remove = owner.snapshot();
        assert_eq!(after_remove.queue.unwrap().items.len(), 1);
        assert_eq!(after_remove.index, 0);
    }

    #[test]
    fn dynamic_compaction_invalidates_visible_queue_row_keys() {
        let owner = QueueOwner::default();
        let items = (0..50)
            .map(|index| item(&format!("track-{index}"), index))
            .collect();
        owner.replace(queue(items, 0, true, false));
        let old_generation = owner.snapshot().queue_generation;
        assert!(owner.select(49).is_some());
        let snapshot = owner.snapshot();
        assert_eq!(snapshot.index, 40);
        assert_eq!(snapshot.queue.unwrap().items.len(), 41);
        assert_ne!(snapshot.queue_generation, old_generation);
    }

    #[test]
    fn repeat_all_wraps_only_complete_finite_queues() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 0), item("b", 1)], 1, false, false))
            .unwrap();
        let QueueAction::Play(wrapped) =
            owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::All)
        else {
            panic!("finite queue wraps")
        };
        assert_eq!(wrapped.item.id, "a");

        owner
            .replace(queue(vec![item("a", 0)], 0, false, true))
            .unwrap();
        assert!(matches!(
            owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::All),
            QueueAction::LoadContinuation(_)
        ));
    }

    #[test]
    fn shuffle_keeps_the_playing_occurrence_and_restores_original_order() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(
                vec![
                    item("a", 0),
                    item("repeat", 1),
                    item("repeat", 2),
                    item("d", 3),
                ],
                1,
                false,
                false,
            ))
            .unwrap();
        let original = owner.snapshot().queue.unwrap().items;

        assert!(owner.shuffle());
        let shuffled = owner.snapshot();
        let shuffled_queue = shuffled.queue.unwrap();
        assert!(shuffled_queue.shuffled);
        assert_eq!(shuffled_queue.items[shuffled.index].id, "repeat");
        assert_eq!(shuffled_queue.items.len(), original.len());
        assert_eq!(
            shuffled_queue
                .items
                .iter()
                .filter(|item| item.id == "repeat")
                .count(),
            2
        );

        assert!(owner.shuffle());
        let restored = owner.snapshot();
        assert!(!restored.queue.as_ref().unwrap().shuffled);
        assert_eq!(
            restored
                .queue
                .unwrap()
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            original
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn shuffle_rejects_dynamic_and_incomplete_queues() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("b", 1)], 0, true, false));
        assert!(!owner.shuffle());
        owner.replace(queue(vec![item("a", 0), item("b", 1)], 0, false, true));
        assert!(!owner.shuffle());
        assert!(owner.shuffle_continuation().is_some());
    }

    #[test]
    fn stale_continuations_cannot_modify_a_replaced_queue() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 0)], 0, false, true))
            .unwrap();
        let QueueAction::LoadContinuation(token) =
            owner.advance(AdvanceReason::NaturalEof, RepeatMode::Off)
        else {
            panic!("continuation expected")
        };
        owner
            .replace(queue(vec![item("new", 0)], 0, false, false))
            .unwrap();
        assert!(!owner.apply_continuation(token, queue(vec![item("stale", 1)], 0, false, false)));
        assert_eq!(owner.snapshot().queue.unwrap().items[0].id, "new");
    }

    #[test]
    fn stale_queue_refresh_cannot_replace_a_newer_user_selection() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0)], 0, true, false));
        let started_from = owner.snapshot();
        owner.replace(queue(vec![item("new", 0)], 0, false, false));
        let stale = queue(vec![item("stale", 0)], 0, true, false);
        assert!(owner
            .replace_if_current(
                started_from.queue_generation,
                started_from.playback_generation,
                stale,
            )
            .is_none());
        assert_eq!(owner.snapshot().queue.unwrap().items[0].id, "new");
    }

    #[test]
    fn stale_player_eof_cannot_advance_a_new_queue_generation() {
        let owner = QueueOwner::default();
        let request = owner
            .replace(queue(vec![item("a", 0), item("b", 1)], 0, false, false))
            .unwrap();
        assert!(owner.bind_player_generation(request.generation, 50));
        assert!(matches!(
            owner.advance_from_player(49, RepeatMode::Off),
            QueueAction::Finished
        ));
        assert_eq!(owner.snapshot().index, 0);
        let QueueAction::Play(next) = owner.advance_from_player(50, RepeatMode::Off) else {
            panic!("current playback EOF should advance")
        };
        assert_eq!(next.item.id, "b");
        assert!(matches!(
            owner.advance_from_player(50, RepeatMode::Off),
            QueueAction::Finished
        ));
    }

    #[test]
    fn continuation_appends_after_overlap_and_preserves_server_context() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 10)], 0, false, true))
            .unwrap();
        let QueueAction::LoadContinuation(token) =
            owner.advance(AdvanceReason::NaturalEof, RepeatMode::Off)
        else {
            panic!("continuation expected")
        };
        let mut page = queue(vec![item("a", 10), item("b", 11)], 0, false, false);
        page.context["rotated"] = json!(true);
        assert!(owner.apply_continuation(token.clone(), page));
        assert!(!owner.apply_continuation(token, queue(vec![item("b", 11)], 0, false, false)));
        let snapshot = owner.snapshot();
        let queue = snapshot.queue.unwrap();
        assert_eq!(
            queue
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(queue.context["queueContextParams"], "session");
        assert_eq!(queue.context["rotated"], true);
    }

    #[test]
    fn explicit_skip_at_queue_tail_survives_the_continuation_fetch() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 4)], 0, true, true))
            .unwrap();
        let QueueAction::LoadContinuation(token) =
            owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::One)
        else {
            panic!("tail skip should fetch the existing radio continuation")
        };
        assert_eq!(token.reason, AdvanceReason::ExplicitSkip);
        let page = queue(vec![item("a", 4), item("b", 5)], 0, true, false);
        assert!(owner.apply_continuation(token.clone(), page));
        let QueueAction::Play(next) = owner.advance_after_continuation(&token) else {
            panic!("continuation should fulfill explicit skip")
        };
        assert_eq!(next.item.id, "b");
        assert_eq!(next.reason, PlayReason::ExplicitSkip);
        assert_eq!(next.radio_skip.as_ref().unwrap().video_id, "a");
    }
}
