//! Single owner for playback order, selection and transition generations.
//!
//! UI shells send intents here and execute returned playback/network requests.
//! The owner deliberately distinguishes explicit Skip from natural EOF: only a
//! user skip carries a YouTube radio-refresh signal.

use neisora_core::{
    model::{Item, Queue},
    queue as queue_ops,
};
use std::{
    hash::BuildHasher,
    sync::{Arc, Mutex},
};

const RADIO_HISTORY: usize = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdvanceReason {
    Unavailable,
    ExplicitSkip,
    NaturalEof,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlayReason {
    Unavailable,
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
pub struct QueueSnapshot<T = Queue> {
    pub queue: Option<T>,
    pub index: usize,
    pub queue_generation: u64,
    pub playback_generation: u64,
    pub player_generation: Option<u64>,
    /// A station/queue lifetime, unaffected by row edits or radio-tail refreshes.
    pub radio_generation: u64,
}

impl QueueSnapshot<Arc<Queue>> {
    pub fn into_owned(self) -> QueueSnapshot {
        let view = self;
        QueueSnapshot {
            queue: view.queue.map(Arc::unwrap_or_clone),
            index: view.index,
            queue_generation: view.queue_generation,
            playback_generation: view.playback_generation,
            player_generation: view.player_generation,
            radio_generation: view.radio_generation,
        }
    }
}
#[derive(Default)]
struct State {
    queue: Option<Arc<Queue>>,
    index: usize,
    queue_generation: u64,
    playback_generation: u64,
    continuation_generation: u64,
    player_generation: Option<u64>,
    radio_generation: u64,
    pending_radio_skip: Option<SkipSignal>,
    playback_history: Vec<Item>,
}

/// Framework-neutral queue owner used by native desktop shells.
#[derive(Default)]
pub struct QueueOwner {
    state: Mutex<State>,
}

/// One consistent progress sample, independent of the number of queued tracks.
pub struct PlaybackView {
    pub item: Option<Item>,
    pub playback_generation: u64,
    pub player_generation: Option<u64>,
}

impl QueueOwner {
    fn read(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn matches_snapshot<T>(&self, snapshot: &QueueSnapshot<T>) -> bool {
        let state = self.read();
        state.queue_generation == snapshot.queue_generation
            && state.playback_generation == snapshot.playback_generation
            && state.player_generation == snapshot.player_generation
    }

    pub fn playback_view(&self) -> PlaybackView {
        let state = self.read();
        PlaybackView {
            item: state
                .queue
                .as_ref()
                .and_then(|q| q.items.get(state.index))
                .cloned(),
            playback_generation: state.playback_generation,
            player_generation: state.player_generation,
        }
    }

    pub fn playback_generation(&self) -> u64 {
        self.read().playback_generation
    }
    pub fn queue_generation(&self) -> u64 {
        self.read().queue_generation
    }
    pub fn has_queue(&self) -> bool {
        self.read().queue.is_some()
    }

    /// The predicate runs under the queue lock and must not re-enter the owner.
    pub fn find_item(&self, matches: impl Fn(&Item) -> bool) -> Option<Item> {
        self.read()
            .queue
            .as_ref()?
            .items
            .iter()
            .find(|item| matches(item))
            .cloned()
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.shared_snapshot().into_owned()
    }

    /// Readers share immutable rows. Edits detach only while a reader is live.
    pub fn shared_snapshot(&self) -> QueueSnapshot<Arc<Queue>> {
        let state = self.read();
        QueueSnapshot {
            queue: state.queue.clone(),
            index: state.index,
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            player_generation: state.player_generation,
            radio_generation: state.radio_generation,
        }
    }

    /// Drop the active queue and invalidate every request derived from it.
    pub fn clear(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.queue = None;
        state.playback_history.clear();
        state.radio_generation = state.radio_generation.wrapping_add(1).max(1);
        state.pending_radio_skip = None;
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
        select_locked(&mut state, index, true)
    }

    /// Whether Previous can choose a different occurrence, rather than restart.
    pub fn can_previous(&self) -> bool {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.queue.is_some() && (state.index > 0 || !state.playback_history.is_empty())
    }

    /// Follow the actual playback path. The bounded history is not persisted.
    pub fn previous(&self) -> Option<PlaybackRequest> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        previous_locked(&mut state)
    }

    pub fn previous_if_current(&self, playback_generation: u64) -> Option<PlaybackRequest> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.playback_generation != playback_generation {
            return None;
        }
        previous_locked(&mut state)
    }

    pub fn advance(&self, reason: AdvanceReason, repeat: RepeatMode) -> QueueAction {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        advance_state(&mut state, reason, repeat)
    }

    /// Retry an advancement after a concurrent page append/edit, never after
    /// another selection has already replaced the active playback request.
    pub fn advance_if_current(
        &self,
        playback_generation: u64,
        reason: AdvanceReason,
        repeat: RepeatMode,
    ) -> QueueAction {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.playback_generation != playback_generation {
            return QueueAction::Finished;
        }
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
        let Some(queue) = state.queue.as_mut().map(Arc::make_mut) else {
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
        self.continuation_token(true)
    }

    /// Get an existing provider/local continuation for an explicit More action.
    pub fn queue_continuation(&self) -> Option<ContinuationToken> {
        self.continuation_token(false)
    }

    fn continuation_token(&self, finite_only: bool) -> Option<ContinuationToken> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let queue = state.queue.as_ref()?;
        if (finite_only && queue.dynamic) || state.index >= queue.items.len() {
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
        self.append_queue_page(token, page, true)
    }

    /// Append without selecting a track or emitting a skip, for finite queues
    /// and radio alike. Invalidate old row commands/Undo as for finite shuffle.
    pub fn apply_queue_continuation(&self, token: ContinuationToken, page: Queue) -> bool {
        self.append_queue_page(token, page, false)
    }

    fn append_queue_page(&self, token: ContinuationToken, page: Queue, finite_only: bool) -> bool {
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
        let Some(queue) = state.queue.as_mut().map(Arc::make_mut) else {
            return false;
        };
        if (finite_only && queue.dynamic) || queue.continuation.as_ref() != Some(&token.endpoint) {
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
        let snapshot = self.shared_snapshot();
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
        state.queue = Some(Arc::new(updated));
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
        let Some(queue) = state.queue.as_mut().map(Arc::make_mut) else {
            return false;
        };
        if let (Some(current), Some(updated)) = (queue.context.as_object_mut(), context.as_object())
        {
            current.extend(updated.clone());
        }
        true
    }

    /// Serialized skip replies may advance server context after another skip,
    /// but only the reply for current playback may rebuild the visible tail.
    /// Ordinary row edits preserve the station lifetime and intentional additions.
    pub fn apply_radio_reply(
        &self,
        radio_generation: u64,
        playback_generation: u64,
        updated: &Queue,
    ) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.radio_generation != radio_generation {
            return false;
        }
        let current_playback = state.playback_generation;
        let index = state.index;
        let Some(queue) = state
            .queue
            .as_mut()
            .map(Arc::make_mut)
            .filter(|q| q.dynamic)
        else {
            return false;
        };
        if let (Some(context), Some(next)) =
            (queue.context.as_object_mut(), updated.context.as_object())
        {
            context.extend(next.clone());
        }
        if current_playback != playback_generation {
            return false;
        }
        let context = queue.context.clone();
        let first = queue
            .items
            .iter()
            .chain(updated.items.iter())
            .map(queue_ops::queue_item_id)
            .max()
            .unwrap_or_default()
            .saturating_add(1);
        let Some((mut queue, index, _)) = queue_ops::refresh_radio(queue, index, updated, first)
        else {
            return false;
        };
        queue.selected = index;
        queue.context = context;
        state.queue = Some(Arc::new(queue));
        state.index = index;
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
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
        state.queue = Some(Arc::new(queue_ops::insert_queued(
            queue,
            state.index,
            item,
            next,
            queue_key,
        )));
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        true
    }

    pub fn remove_many(&self, positions: &[usize]) {
        self.remove_many_if_current(self.queue_generation(), positions);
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
        state.queue = Some(Arc::new(queue));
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
        state.queue = Some(Arc::new(queue_ops::move_queued(
            queue,
            state.index,
            from,
            to,
            format!("native-move-{next_generation}-{from}"),
        )));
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
            queue: Some((**queue).clone()),
            index: state.index,
            queue_generation: state.queue_generation,
            playback_generation: state.playback_generation,
            player_generation: state.player_generation,
            radio_generation: state.radio_generation,
        };
        let mut updated = (**queue).clone();
        updated.items.truncate(state.index + 1);
        updated.continuation = None;
        updated.dynamic = false;
        updated.shuffled = false;
        updated.context = serde_json::json!({"manual": true});
        state.queue = Some(Arc::new(updated));
        state.radio_generation = state.radio_generation.wrapping_add(1).max(1);
        state.pending_radio_skip = None;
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
        state.queue = Some(Arc::new(queue));
        state.radio_generation = state.radio_generation.wrapping_add(1).max(1);
        state.pending_radio_skip = None;
        state.index = previous.index;
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
        true
    }
}

fn remember_current(state: &mut State, next_id: &str) {
    let Some(current) = state
        .queue
        .as_ref()
        .and_then(|queue| queue.items.get(state.index))
        .filter(|item| item.id != next_id)
        .cloned()
    else {
        return;
    };
    if state.playback_history.len() >= RADIO_HISTORY {
        state.playback_history.remove(0);
    }
    state.playback_history.push(current);
}

fn previous_locked(state: &mut State) -> Option<PlaybackRequest> {
    state.queue.as_ref()?;
    let index = if let Some(track) = state.playback_history.pop() {
        let found = state.queue.as_ref()?.items.iter().position(|item| {
            item.id == track.id
                && if let Some(key) = &track.queue_key {
                    item.queue_key.as_ref() == Some(key)
                } else if let Some(key) = provider_occurrence(&track) {
                    provider_occurrence(item) == Some(key)
                } else {
                    item.queue_position == track.queue_position
                }
        });
        if let Some(index) = found {
            index
        } else {
            state
                .queue
                .as_mut()
                .map(Arc::make_mut)?
                .items
                .insert(0, track);
            state.index += 1;
            state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
            state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
            0
        }
    } else {
        state.index.checked_sub(1)?
    };
    select_locked(state, index, false)
}

fn select_locked(state: &mut State, index: usize, remember: bool) -> Option<PlaybackRequest> {
    let queue = state.queue.as_ref()?;
    if index >= queue.items.len() {
        return None;
    }
    // Finite selection cannot compact or deduplicate the tail.
    if !queue.dynamic {
        if remember {
            let id = queue.items[index].id.clone();
            remember_current(state, &id);
        }
        state.index = index;
        return Some(begin_play(state, PlayReason::Selection, false, None));
    }
    let old_occurrences: Vec<_> = queue
        .items
        .iter()
        .map(|item| (item.id.clone(), item.queue_key.clone()))
        .collect();
    if remember {
        let id = queue.items[index].id.clone();
        remember_current(state, &id);
    }
    state.index = index;
    let (queue, index) = queue_ops::compact_queue(
        Arc::unwrap_or_clone(state.queue.take()?),
        index,
        RADIO_HISTORY,
    );
    state.queue = Some(Arc::new(queue_ops::normalize_radio(queue, index)));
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
    Some(begin_play(state, PlayReason::Selection, false, None))
}

fn replace_locked(state: &mut State, mut queue: Queue) -> Option<PlaybackRequest> {
    if queue.items.is_empty() {
        return None;
    }
    state.radio_generation = state.radio_generation.wrapping_add(1).max(1);
    state.pending_radio_skip = None;
    let index = queue.selected.min(queue.items.len() - 1);
    remember_current(state, &queue.items[index].id);
    queue.items = queue_ops::positioned(&queue.items, 0);
    queue = queue_ops::normalize_radio(queue, index);
    queue.selected = index;
    state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
    state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
    state.queue = Some(Arc::new(queue));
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
    let next_id = queue.items[next].id.clone();
    remember_current(state, &next_id);
    state.index = next;
    let play_reason = match reason {
        AdvanceReason::Unavailable => PlayReason::Unavailable,
        AdvanceReason::ExplicitSkip => PlayReason::ExplicitSkip,
        AdvanceReason::NaturalEof => PlayReason::NaturalEof,
    };
    QueueAction::Play(Box::new(begin_play(
        state,
        play_reason,
        reason != AdvanceReason::ExplicitSkip,
        radio_skip,
    )))
}

fn begin_play(
    state: &mut State,
    reason: PlayReason,
    automatic: bool,
    radio_skip: Option<SkipSignal>,
) -> PlaybackRequest {
    if state.index > RADIO_HISTORY && state.queue.as_ref().is_some_and(|queue| queue.dynamic) {
        let (queue, index) = queue_ops::compact_queue(
            Arc::unwrap_or_clone(state.queue.take().expect("queue exists before playback")),
            state.index,
            RADIO_HISTORY,
        );
        state.queue = Some(Arc::new(queue));
        state.index = index;
        state.queue_generation = state.queue_generation.wrapping_add(1).max(1);
        state.continuation_generation = state.continuation_generation.wrapping_add(1).max(1);
    }
    state.playback_generation = state.playback_generation.wrapping_add(1).max(1);
    state.player_generation = None;
    let queue = state
        .queue
        .as_mut()
        .map(Arc::make_mut)
        .expect("queue exists before playback");
    queue.selected = state.index;
    if let Some(signal) = radio_skip {
        state.pending_radio_skip = Some(signal);
    }
    let target = &queue.items[state.index];
    let radio_skip = if queue.dynamic && !target.manual && target.source.as_deref() != Some("local")
    {
        state.pending_radio_skip.take().map(|mut signal| {
            // Interaction belongs to the skipped occurrence; /next targets the
            // newly selected provider occurrence, with its original endpoint.
            signal.endpoint = target.endpoint.clone();
            signal.context = queue.context.clone();
            signal
        })
    } else {
        None
    };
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

#[derive(Hash, PartialEq, Eq)]
enum ProviderOccurrence<'a> {
    Local(&'a str),
    Entry(&'a str, &'a str),
    Index(&'a str, Option<&'a str>, u64),
}

fn provider_occurrence(item: &Item) -> Option<ProviderOccurrence<'_>> {
    if item.source.as_deref() == Some("local") {
        return Some(ProviderOccurrence::Local(&item.id));
    }
    if let Some(id) = item.set_video_id.as_deref().filter(|id| !id.is_empty()) {
        return Some(ProviderOccurrence::Entry(&item.id, id));
    }
    let endpoint = item
        .endpoint
        .get("watchEndpoint")
        .or_else(|| item.endpoint.get("watchPlaylistEndpoint"))
        .unwrap_or(&item.endpoint);
    let index = endpoint.get("index")?;
    let index = index.as_u64().or_else(|| index.as_str()?.parse().ok())?;
    (index <= 9_007_199_254_740_991).then_some(ProviderOccurrence::Index(
        &item.id,
        endpoint
            .get("playlistId")
            .and_then(serde_json::Value::as_str),
        index,
    ))
}

fn append_continuation(queue: &mut Queue, page: &Queue) {
    let additions = if queue.dynamic {
        // A radio response can place fresh items before an echoed old tail.
        // Normalize the whole page, never slice by a repeated video ID.
        let mut blocked = queue.excluded.clone();
        blocked.extend(queue.items.iter().map(|item| item.id.clone()));
        queue_ops::radio_recommendations(&page.items, &blocked)
    } else {
        // Playlist duplicates are separate occurrences. Only remove an echo
        // when the provider supplied the same entry ID/index, not just its song.
        let mut known: std::collections::HashSet<_> = queue
            .items
            .iter()
            .filter(|item| !item.manual)
            .filter_map(provider_occurrence)
            .collect();
        page.items
            .iter()
            .filter(|item| provider_occurrence(item).is_none_or(|key| known.insert(key)))
            .cloned()
            .collect()
    };
    let repeated = queue.continuation == page.continuation;
    let additions = if queue.dynamic {
        let last_server = queue
            .items
            .iter()
            .enumerate()
            .rev()
            .find(|(_, item)| !item.manual && item.source.as_deref() != Some("local"));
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
    let empty = additions.is_empty();
    queue.items.extend(additions);
    if repeated && empty {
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

    #[test]
    fn radio_refresh_keeps_manual_edits_and_rejects_replaced_station() {
        let owner = QueueOwner::default();
        owner.replace(queue(
            vec![item("a", 0), item("b", 1), item("c", 2)],
            0,
            true,
            false,
        ));
        owner.select(1);
        let request = owner.snapshot();
        owner.bind_player_generation(request.playback_generation, 42);
        owner.insert(item("manual", 5), true, "manual-one".into());
        let before = owner.snapshot();
        let mut reply = queue(
            vec![
                item("b", 1),
                item("a", 0),
                item("new", 3),
                item("new", 4),
                item("c", 5),
            ],
            0,
            true,
            false,
        );
        reply.update_section = Some("QUEUE_UPDATE_SECTION_QUEUE".into());
        reply.context = json!({"queueContextParams":"fresh"});
        assert!(owner.apply_radio_reply(
            request.radio_generation,
            request.playback_generation,
            &reply
        ));
        let after = owner.snapshot();
        assert_eq!(after.player_generation, Some(42));
        assert_eq!(after.playback_generation, request.playback_generation);
        assert_eq!(after.radio_generation, request.radio_generation);
        assert_ne!(after.queue_generation, before.queue_generation);
        let queue = after.queue.unwrap();
        assert_eq!(queue.items[after.index].id, "b");
        assert_eq!(queue.items[after.index + 1].id, "manual");
        assert_eq!(queue.items.iter().filter(|i| i.id == "new").count(), 1);
        assert_eq!(queue.context["queueContextParams"], "fresh");
        owner.replace(super::tests::queue(vec![item("other", 0)], 0, true, false));
        assert!(!owner.apply_radio_reply(
            request.radio_generation,
            request.playback_generation,
            &reply
        ));
        assert_eq!(owner.snapshot().queue.unwrap().items[0].id, "other");
    }

    #[test]
    fn obsolete_skip_reply_advances_context_without_replacing_newer_playback() {
        let owner = QueueOwner::default();
        owner.replace(queue(
            vec![item("a", 0), item("b", 1), item("c", 2)],
            0,
            true,
            false,
        ));
        owner.select(1);
        let skipped = owner.snapshot();
        owner.select(2);
        let current = owner.snapshot();
        let mut reply = queue(vec![item("late", 3)], 0, true, false);
        reply.context = json!({"queueContextParams":"after-older-skip"});
        assert!(!owner.apply_radio_reply(
            skipped.radio_generation,
            skipped.playback_generation,
            &reply
        ));
        let after = owner.snapshot();
        assert_eq!(after.queue_generation, current.queue_generation);
        assert_eq!(after.playback_generation, current.playback_generation);
        let queue = after.queue.unwrap();
        assert_eq!(queue.items[after.index].id, "c");
        assert_eq!(queue.context["queueContextParams"], "after-older-skip");
        assert!(!queue.items.iter().any(|i| i.id == "late"));
    }

    #[test]
    fn automatic_skip_waits_through_manual_tracks_until_provider_reentry() {
        let owner = QueueOwner::default();
        let mut manual = item("manual", 1);
        manual.manual = true;
        owner.replace(queue(
            vec![item("a", 0), manual, item("b", 2)],
            0,
            true,
            false,
        ));
        let QueueAction::Play(manual) = owner.advance(AdvanceReason::ExplicitSkip, RepeatMode::Off)
        else {
            panic!("manual playback");
        };
        assert!(manual.radio_skip.is_none());
        let QueueAction::Play(next) = owner.advance(AdvanceReason::NaturalEof, RepeatMode::Off)
        else {
            panic!("provider playback");
        };
        let signal = next.radio_skip.unwrap();
        assert_eq!(signal.video_id, "a");
        assert_eq!(signal.queue_position, 0);
        assert_eq!(signal.endpoint["watchEndpoint"]["videoId"], "b");
        assert!(next.automatic);
    }

    fn item(id: &str, position: u64) -> Item {
        Item {
            artist_links: Vec::new(),
            album_link: None,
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
    fn progress_uses_selected_occurrence_and_invalidates_on_clear() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("a", 1)], 1, false, false));
        let view = owner.playback_view();
        assert_eq!(view.item.unwrap().endpoint, item("a", 1).endpoint);
        assert_eq!(
            view.playback_generation,
            owner.snapshot().playback_generation
        );
        assert_eq!(view.player_generation, owner.snapshot().player_generation);
        owner.clear();
        assert_ne!(view.playback_generation, owner.playback_generation());
        assert!(owner.playback_view().item.is_none());
    }

    #[test]
    fn shared_snapshots_detach_only_on_edit() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("a", 1)], 0, false, false));
        let before = owner.shared_snapshot();
        let rows = before.queue.as_ref().unwrap();
        assert!(Arc::ptr_eq(
            rows,
            owner.shared_snapshot().queue.as_ref().unwrap()
        ));
        owner.select(1).unwrap();
        assert_eq!(rows.selected, 0);
        assert_eq!(owner.shared_snapshot().queue.unwrap().selected, 1);
        assert!(!owner.matches_snapshot(&before));
    }

    #[test]
    #[ignore = "manual queue read benchmark"]
    fn measure_progress_reads() {
        use std::{hint::black_box, time::Instant};
        for count in [1000, 10000, 50000] {
            let owner = QueueOwner::default();
            owner.replace(queue(
                (0..count).map(|i| item("abcdefghijk", i)).collect(),
                1,
                false,
                false,
            ));
            let start = Instant::now();
            for _ in 0..10 {
                black_box(owner.snapshot());
            }
            let full = start.elapsed() / 10;
            let start = Instant::now();
            for _ in 0..10000 {
                black_box(owner.shared_snapshot());
            }
            let shared = start.elapsed() / 10000;
            let start = Instant::now();
            for i in 0..1000 {
                black_box(owner.select(i));
            }
            let selection = start.elapsed() / 1000;
            let start = Instant::now();
            for _ in 0..10000 {
                black_box(owner.playback_view());
            }
            eprintln!(
                "{count} rows: full {full:?}, shared {shared:?}, select {selection:?}, progress {:?}",
                start.elapsed() / 10000
            );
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
    fn unavailable_never_repeats_or_sends_explicit_skip() {
        let owner = QueueOwner::default();
        owner
            .replace(queue(vec![item("a", 8), item("b", 9)], 0, true, false))
            .unwrap();
        let QueueAction::Play(play) = owner.advance(AdvanceReason::Unavailable, RepeatMode::One)
        else {
            panic!()
        };
        assert!(play.automatic && play.radio_skip.is_none());
        assert_eq!(play.item.id, "b");
        assert!(matches!(
            owner.advance(AdvanceReason::Unavailable, RepeatMode::Off),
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
        assert_eq!(
            explicit.radio_skip.as_ref().unwrap().endpoint["watchEndpoint"]["videoId"],
            "b"
        );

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
    fn radio_advancement_bounds_played_rows_without_rewriting_provider_positions() {
        for reason in [AdvanceReason::NaturalEof, AdvanceReason::ExplicitSkip] {
            let owner = QueueOwner::default();
            owner.replace(queue(
                (0..150).map(|i| item(&format!("track-{i}"), i)).collect(),
                0,
                true,
                true,
            ));
            let mut local = item("future-local", 0);
            local.source = Some("local".into());
            owner.insert(local, false, "manual-future".into());
            let station = owner.snapshot().radio_generation;
            for n in 1..120 {
                let QueueAction::Play(request) = owner.advance(reason, RepeatMode::Off) else {
                    panic!("next row expected");
                };
                let snapshot = owner.snapshot();
                let queue = snapshot.queue.unwrap();
                assert_eq!(request.item.id, format!("track-{n}"));
                assert_eq!(snapshot.index, n.min(RADIO_HISTORY));
                assert_eq!(queue.items.len(), 151 - n.saturating_sub(RADIO_HISTORY));
                assert_eq!(queue_ops::queue_position(&request.item, 0), n as u64);
                assert_eq!(queue_ops::queue_item_id(&request.item), n as u64);
                assert_eq!(snapshot.radio_generation, station);
                assert_eq!(queue.context["queueContextParams"], "session");
                assert_eq!(
                    queue.items.last().unwrap().queue_key.as_deref(),
                    Some("manual-future")
                );
                if reason == AdvanceReason::ExplicitSkip {
                    let skip = request.radio_skip.unwrap();
                    assert_eq!(skip.queue_position, n as u64 - 1);
                    assert_eq!(skip.endpoint["watchEndpoint"]["index"], n as u64);
                } else {
                    assert!(request.radio_skip.is_none());
                }
                assert!(owner.state.lock().unwrap().playback_history.len() <= RADIO_HISTORY);
            }
            let before = owner.snapshot();
            let QueueAction::Play(repeat) =
                owner.advance(AdvanceReason::NaturalEof, RepeatMode::One)
            else {
                panic!("repeat expected");
            };
            assert_eq!(repeat.item.id, "track-119");
            assert_eq!(owner.snapshot().queue_generation, before.queue_generation);
        }
    }

    #[test]
    fn previous_follows_visited_selections_across_queues_and_clears_on_reset() {
        let owner = QueueOwner::default();
        owner.replace(queue(
            vec![item("a", 0), item("b", 1), item("c", 2), item("d", 3)],
            0,
            false,
            false,
        ));
        assert!(owner.previous().is_none());
        owner.select(3);
        assert_eq!(owner.previous().unwrap().item.id, "a");
        owner.select(2);
        let prior = owner.snapshot().playback_generation;
        owner.replace(queue(vec![item("other", 0)], 0, false, false));
        assert!(owner.previous_if_current(prior).is_none());
        assert_eq!(owner.previous().unwrap().item.id, "c");
        assert_eq!(owner.previous().unwrap().item.id, "a");
        owner.clear();
        owner.replace(queue(vec![item("new-account", 0)], 0, false, false));
        assert!(owner.previous().is_none());
    }

    #[test]
    fn previous_returns_the_last_finite_item_after_repeat_all_wraps() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("b", 1)], 1, false, false));
        let QueueAction::Play(next) = owner.advance(AdvanceReason::NaturalEof, RepeatMode::All)
        else {
            panic!("wrap expected");
        };
        assert_eq!(next.item.id, "a");
        let previous = owner.previous().unwrap();
        assert_eq!(previous.item.id, "b");
        assert_eq!(previous.reason, PlayReason::Selection);
        assert!(!previous.automatic);
        assert!(previous.radio_skip.is_none());
    }

    #[test]
    fn restoring_a_large_radio_queue_compacts_its_past_without_selecting_another_track() {
        let owner = QueueOwner::default();
        let request = owner
            .replace(queue(
                (0..120).map(|i| item(&format!("track-{i}"), i)).collect(),
                90,
                true,
                true,
            ))
            .unwrap();
        let snapshot = owner.snapshot();
        assert_eq!(request.item.id, "track-90");
        assert_eq!(snapshot.index, RADIO_HISTORY);
        assert_eq!(snapshot.queue.unwrap().items[0].id, "track-50");
        assert!(owner.state.lock().unwrap().playback_history.is_empty());
    }

    #[test]
    fn radio_continuation_keeps_fresh_items_before_an_echoed_old_tail() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 8), item("b", 9)], 0, true, true));
        let token = owner.queue_continuation().unwrap();
        assert!(owner.apply_queue_continuation(
            token,
            queue(
                vec![item("c", 10), item("b", 9), item("d", 11), item("d", 11)],
                0,
                true,
                false,
            )
        ));
        assert_eq!(
            owner
                .snapshot()
                .queue
                .unwrap()
                .items
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "d"]
        );
    }

    #[test]
    fn finite_pages_keep_distinct_occurrences_of_the_same_song_and_manual_repeats() {
        let owner = QueueOwner::default();
        let mut first = item("a", 0);
        first.set_video_id = Some("first-entry".into());
        owner.replace(queue(vec![first.clone(), item("b", 1)], 0, false, true));
        assert!(owner.remove_many_if_current(owner.snapshot().queue_generation, &[1]));
        owner.insert(item("b", 1), false, "manual-repeat".into());
        let mut repeated = item("a", 0);
        repeated.set_video_id = Some("second-entry".into());
        let page = queue(
            vec![first, item("b", 1), item("a", 2), repeated],
            0,
            false,
            false,
        );
        assert!(owner.apply_queue_continuation(owner.queue_continuation().unwrap(), page));
        let queue = owner.snapshot().queue.unwrap();
        assert_eq!(
            queue
                .items
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "b", "a", "a"]
        );
        assert!(queue.items[1].manual);
        assert_eq!(queue.items[4].set_video_id.as_deref(), Some("second-entry"));
    }

    #[test]
    fn explicit_radio_page_preserves_playback_manual_repeats_and_context() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("b", 1)], 0, true, true));
        assert!(owner.insert(item("a", 0), false, "manual-repeat".into()));
        let before = owner.snapshot();
        owner.bind_player_generation(before.playback_generation, 77);
        assert!(owner.shuffle_continuation().is_none());
        let token = owner.queue_continuation().unwrap();
        let mut page = queue(
            vec![item("b", 1), item("c", 2), item("c", 3), item("a", 4)],
            0,
            true,
            false,
        );
        page.context["rotated"] = json!("next-context");
        assert!(owner.apply_queue_continuation(token.clone(), page.clone()));
        assert!(!owner.apply_queue_continuation(token, page));
        let after = owner.snapshot();
        assert_eq!(after.index, before.index);
        assert_eq!(after.playback_generation, before.playback_generation);
        assert_eq!(after.player_generation, Some(77));
        assert_ne!(after.queue_generation, before.queue_generation);
        let queue = after.queue.unwrap();
        assert_eq!(
            queue
                .items
                .iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "a", "c"]
        );
        assert!(queue.items[2].manual);
        assert_eq!(queue.context["rotated"], "next-context");
        assert_eq!(queue.context["queueContextParams"], "session");
    }

    #[test]
    fn explicit_radio_page_rejects_late_replies_after_edits_and_selection() {
        let owner = QueueOwner::default();
        owner.replace(queue(vec![item("a", 0), item("b", 1)], 0, true, true));
        let token = owner.queue_continuation().unwrap();
        owner.insert(item("manual", 0), true, "manual-next".into());
        assert!(!owner.apply_queue_continuation(token, queue(vec![item("c", 2)], 0, true, false)));
        let token = owner.queue_continuation().unwrap();
        owner.select(1);
        assert!(!owner.apply_queue_continuation(token, queue(vec![item("c", 2)], 0, true, false)));
    }

    #[test]
    fn eof_waiting_for_more_advances_once_from_the_new_tail() {
        let owner = QueueOwner::default();
        let playing = owner
            .replace(queue(vec![item("a", 0)], 0, true, true))
            .unwrap();
        owner.bind_player_generation(playing.generation, 7);
        let QueueAction::LoadContinuation(eof) = owner.advance_from_player(7, RepeatMode::Off)
        else {
            panic!("EOF should wait for the existing continuation");
        };
        let manual = owner.queue_continuation().unwrap();
        let page = queue(vec![item("a", 0), item("b", 1)], 0, true, false);
        assert!(owner.apply_queue_continuation(manual, page.clone()));
        assert!(!owner.apply_continuation(eof.clone(), page));
        let QueueAction::Play(next) =
            owner.advance_if_current(eof.playback_generation, eof.reason, eof.repeat)
        else {
            panic!("EOF should use the already appended page");
        };
        assert_eq!(next.item.id, "b");
        assert_eq!(next.reason, PlayReason::NaturalEof);
        assert!(next.radio_skip.is_none());
        assert!(matches!(
            owner.advance_if_current(eof.playback_generation, eof.reason, eof.repeat),
            QueueAction::Finished
        ));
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
