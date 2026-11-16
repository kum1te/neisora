//! Framework-neutral queue transformations shared by native desktop shells.
//!
//! The Svelte shell remains the current queue owner during migration. Keep these
//! operations behavior-compatible with `src/queue.ts` until the native shell
//! takes ownership, and preserve the distinction between endpoint IDs, reported
//! listening positions, and visible row indices.

use crate::model::{Item, Queue};
use serde_json::json;
use std::collections::HashSet;

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const RADIO_HISTORY: usize = 40;
const MAX_EXCLUDED: usize = 1000;

/// Listening position is independent of endpoint item IDs and visible indices.
pub fn queue_position(item: &Item, fallback: u64) -> u64 {
    if let Some(position) = item.queue_position {
        return position;
    }
    let Some(index) = item.endpoint.pointer("/watchEndpoint/index") else {
        return fallback;
    };
    let position = index
        .as_u64()
        .or_else(|| index.as_str().and_then(|value| value.parse::<u64>().ok()));
    position
        .filter(|value| *value <= MAX_SAFE_INTEGER)
        .unwrap_or(fallback)
}

pub fn positioned(items: &[Item], first: u64) -> Vec<Item> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut item = item.clone();
            item.queue_position = Some(queue_position(&item, first.saturating_add(index as u64)));
            item
        })
        .collect()
}

/// Older entries are already kept in bounded back-button history.
pub fn compact_queue(queue: Queue, index: usize, keep_past: usize) -> (Queue, usize) {
    if !queue.dynamic {
        return (queue, index);
    }
    let removed = index.saturating_sub(keep_past);
    if removed == 0 {
        return (queue, index);
    }
    let mut queue = queue;
    queue.items.drain(..removed.min(queue.items.len()));
    queue.selected = index - removed;
    (queue, index - removed)
}

/// Endpoint IDs used by the provider are not listening positions.
pub fn queue_item_id(item: &Item) -> u64 {
    let mut item = item.clone();
    item.queue_position = None;
    queue_position(&item, 0)
}

pub fn radio_tail(items: &[Item], position: u64, first_id: u64) -> Vec<Item> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut item = item.clone();
            let endpoint_index = first_id.saturating_add(index as u64);
            item.queue_position = Some(position.saturating_add(index as u64));
            if !item.endpoint.is_object() {
                item.endpoint = json!({});
            }
            if !item.endpoint["watchEndpoint"].is_object() {
                item.endpoint["watchEndpoint"] = json!({});
            }
            item.endpoint["watchEndpoint"]["index"] = json!(endpoint_index);
            item
        })
        .collect()
}

/// Recommendations are deduplicated; manual repetitions remain intentional.
pub fn radio_recommendations(items: &[Item], blocked: &[String]) -> Vec<Item> {
    let mut seen: HashSet<&str> = blocked.iter().map(String::as_str).collect();
    seen.extend(
        items
            .iter()
            .filter(|item| item.manual || item.source.as_deref() == Some("local"))
            .map(|item| item.id.as_str()),
    );
    let mut result = Vec::new();
    for item in items {
        if item.manual || item.source.as_deref() == Some("local") || seen.insert(item.id.as_str()) {
            result.push(item.clone());
        }
    }
    result
}

/// Retain the selected occurrence and clean only its automatic future.
pub fn normalize_radio(queue: Queue, index: usize) -> Queue {
    if !queue.dynamic || index >= queue.items.len() {
        return queue;
    }
    let start = index.saturating_sub(RADIO_HISTORY);
    let blocked: Vec<String> = queue.items[start..=index]
        .iter()
        .map(|item| item.id.clone())
        .collect();
    let clean = radio_recommendations(&queue.items[index + 1..], &blocked);
    if clean.len() == queue.items.len() - index - 1 {
        return queue;
    }
    let mut queue = queue;
    queue.items.truncate(index + 1);
    queue.items.extend(clean);
    queue
}

/// Replace a radio tail while keeping the current track and user additions.
pub fn refresh_radio(
    queue: &Queue,
    index: usize,
    next: &Queue,
    first_id: u64,
) -> Option<(Queue, usize, u64)> {
    let track = queue.items.get(index)?;
    let selected = next
        .items
        .get(next.selected)
        .filter(|item| item.id == track.id)
        .map(|_| next.selected)
        .or_else(|| next.items.iter().position(|item| item.id == track.id));
    let tail = if next.update_section.as_deref() == Some("QUEUE_UPDATE_SECTION_QUEUE") {
        next.items.clone()
    } else if let Some(selected) = selected {
        next.items[selected + 1..].to_vec()
    } else {
        next.items.clone()
    };
    let past_start = index.saturating_sub(RADIO_HISTORY);
    let past = queue.items[past_start..index].to_vec();

    let mut manual = Vec::<(Item, usize)>::new();
    let mut preceding = 0;
    for item in &queue.items[index + 1..] {
        if item.manual || item.source.as_deref() == Some("local") {
            manual.push((item.clone(), preceding));
        } else {
            preceding += 1;
        }
    }

    let mut excluded = queue.excluded.clone();
    excluded.extend(manual.iter().map(|(item, _)| item.id.clone()));
    excluded.extend(past.iter().map(|item| item.id.clone()));
    excluded.push(track.id.clone());
    let excluded = unique_strings(&excluded);
    let recommendations = radio_recommendations(&tail, &excluded);
    let mut server = radio_tail(
        &recommendations,
        queue_position(track, index as u64).saturating_add(1),
        first_id,
    );
    for (offset, (item, after)) in manual.into_iter().enumerate() {
        let at = after
            .min(server.len())
            .saturating_add(offset)
            .min(server.len());
        server.insert(at, item);
    }

    let mut updated = next.clone();
    updated.excluded = queue.excluded.clone();
    updated.items = past;
    updated.items.push(track.clone());
    updated.items.extend(server);
    updated.selected =
        updated.items.len() - (recommendations.len() + manual_count(&queue.items[index + 1..])) - 1;
    let next_id = first_id.saturating_add(recommendations.len() as u64);
    Some((updated.clone(), updated.selected, next_id))
}

fn manual_count(items: &[Item]) -> usize {
    items
        .iter()
        .filter(|item| item.manual || item.source.as_deref() == Some("local"))
        .count()
}

fn unique_strings(values: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .iter()
        .filter(|value| seen.insert(value.as_str()))
        .cloned()
        .collect()
}

pub fn insert_queued(
    queue: &Queue,
    index: usize,
    mut item: Item,
    next: bool,
    queue_key: String,
) -> Queue {
    item.manual = true;
    item.queue_key = Some(queue_key);
    let at = if next {
        index.saturating_add(1).min(queue.items.len())
    } else {
        queue.items.len()
    };
    let mut updated = queue.clone();
    updated.items.insert(at, item);
    updated
}

pub fn remove_queued(queue: &Queue, index: usize, at: usize) -> (Queue, usize) {
    if at == index || at >= queue.items.len() {
        return (queue.clone(), index);
    }
    let mut updated = queue.clone();
    let item = &updated.items[at];
    if !item.manual && item.source.as_deref() != Some("local") {
        updated.excluded.push(item.id.clone());
        updated.excluded = unique_strings(&updated.excluded);
        if updated.excluded.len() > MAX_EXCLUDED {
            updated
                .excluded
                .drain(..updated.excluded.len() - MAX_EXCLUDED);
        }
    }
    updated.items.remove(at);
    (updated, index - usize::from(at < index))
}

pub fn move_queued(
    queue: &Queue,
    index: usize,
    from: usize,
    to: usize,
    queue_key: String,
) -> Queue {
    if from <= index
        || to <= index
        || from >= queue.items.len()
        || to >= queue.items.len()
        || from == to
    {
        return queue.clone();
    }
    let mut updated = queue.clone();
    let mut item = updated.items.remove(from);
    item.manual = true;
    if item.queue_key.is_none() {
        item.queue_key = Some(queue_key);
    }
    updated.items.insert(to, item);
    updated
}

/// Shuffle only the unplayed tail. `choose` must return an index in `0..=upper`.
pub fn shuffle_queue<F>(queue: &Queue, index: usize, mut choose: F) -> Queue
where
    F: FnMut(usize) -> usize,
{
    if queue.dynamic || queue.continuation.is_some() || index >= queue.items.len() {
        return queue.clone();
    }
    let mut items = queue.items.clone();
    for (position, item) in items.iter_mut().enumerate() {
        if queue.shuffled {
            item.shuffle_order.get_or_insert(position);
        } else {
            item.shuffle_order = Some(position);
        }
    }
    let mut tail = items.split_off(index + 1);
    if queue.shuffled {
        tail.sort_by_key(|item| item.shuffle_order.unwrap_or(0));
    } else {
        for upper in (1..tail.len()).rev() {
            let selected = choose(upper).min(upper);
            tail.swap(upper, selected);
        }
    }
    items.extend(tail);
    let mut updated = queue.clone();
    updated.shuffled = !queue.shuffled;
    updated.items = items;
    updated
}

pub fn remove_many_queued(queue: &Queue, index: usize, positions: &[usize]) -> (Queue, usize) {
    let removed: HashSet<usize> = positions
        .iter()
        .copied()
        .filter(|position| *position < queue.items.len() && *position != index)
        .collect();
    if removed.is_empty() {
        return (queue.clone(), index);
    }
    let blocked: Vec<String> = queue
        .items
        .iter()
        .enumerate()
        .filter(|(position, item)| {
            removed.contains(position) && !item.manual && item.source.as_deref() != Some("local")
        })
        .map(|(_, item)| item.id.clone())
        .collect();
    let mut updated = queue.clone();
    updated.items = queue
        .items
        .iter()
        .enumerate()
        .filter(|(position, _)| !removed.contains(position))
        .map(|(_, item)| item.clone())
        .collect();
    updated.excluded.extend(blocked);
    updated.excluded = unique_strings(&updated.excluded);
    if updated.excluded.len() > MAX_EXCLUDED {
        updated
            .excluded
            .drain(..updated.excluded.len() - MAX_EXCLUDED);
    }
    let before = removed.iter().filter(|position| **position < index).count();
    (updated, index - before)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, index: u64) -> Item {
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
            endpoint: json!({"watchEndpoint":{"videoId":id,"index":index}}),
            play: None,
            duration: String::new(),
            selected: false,
        }
    }

    fn queue(items: Vec<Item>, selected: usize, dynamic: bool) -> Queue {
        Queue {
            update_section: None,
            title: "test".into(),
            items,
            continuation: None,
            context: json!({"playlistId":"RDmix"}),
            selected,
            dynamic,
            shuffled: false,
            excluded: Vec::new(),
        }
    }

    #[test]
    fn endpoint_ids_positions_and_visible_indices_stay_distinct() {
        let mut entry = item("song", 9000);
        entry.queue_position = Some(14);
        assert_eq!(queue_position(&entry, 2), 14);
        entry.queue_position = None;
        assert_eq!(queue_position(&entry, 2), 9000);
        assert_eq!(queue_item_id(&entry), 9000);
    }

    #[test]
    fn endpoint_string_indices_and_unsafe_values_fall_back_safely() {
        let mut entry = item("song", 0);
        entry.endpoint["watchEndpoint"]["index"] = json!("17007");
        assert_eq!(queue_position(&entry, 3), 17007);
        entry.endpoint["watchEndpoint"]["index"] = json!(MAX_SAFE_INTEGER + 1);
        assert_eq!(queue_position(&entry, 3), 3);
    }

    #[test]
    fn recommendations_deduplicate_only_automatic_tracks() {
        let mut manual_one = item("same", 0);
        manual_one.manual = true;
        let mut manual_two = manual_one.clone();
        manual_two.queue_key = Some("another-occurrence".into());
        let items = vec![
            item("same", 1),
            manual_one,
            manual_two,
            item("same", 2),
            item("other", 3),
        ];
        let result = radio_recommendations(&items, &[]);
        assert_eq!(result.len(), 3);
        assert!(result[0].manual && result[1].manual);
        assert_eq!(result[2].id, "other");
    }

    #[test]
    fn normalization_removes_automatic_repeats_but_keeps_manual_occurrences() {
        let current = item("current", 1);
        let mut manual_repeat = item("current", 3);
        manual_repeat.manual = true;
        manual_repeat.queue_key = Some("repeat-1".into());
        let queue = queue(
            vec![
                item("past", 0),
                current.clone(),
                current,
                manual_repeat,
                item("next", 4),
                item("next", 5),
            ],
            1,
            true,
        );
        let normalized = normalize_radio(queue, 1);
        assert_eq!(
            normalized
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["past", "current", "current", "next"]
        );
        assert!(normalized.items[2].manual);
    }

    #[test]
    fn refresh_keeps_anchor_manual_occurrences_and_endpoint_identity() {
        let mut current_items = vec![item("past", 0), item("playing", 9000), item("old", 9001)];
        current_items[2].manual = true;
        current_items[2].queue_key = Some("manual-occurrence".into());
        let current = queue(current_items, 1, true);
        let mut next = queue(
            vec![item("auto", 50), item("playing", 51), item("auto", 52)],
            1,
            true,
        );
        next.update_section = Some("QUEUE_UPDATE_SECTION_QUEUE".into());
        let (updated, index, next_id) = refresh_radio(&current, 1, &next, 100).unwrap();
        assert_eq!(updated.items[index].id, "playing");
        assert_eq!(updated.items[0].id, "past");
        assert_eq!(updated.items[2].id, "old");
        assert_eq!(
            updated.items[2].queue_key.as_deref(),
            Some("manual-occurrence")
        );
        assert_eq!(updated.items[3].id, "auto");
        assert_eq!(updated.items[3].queue_position, Some(9001));
        assert_eq!(updated.items[3].endpoint["watchEndpoint"]["index"], 100);
        assert_eq!(next_id, 101);
    }

    #[test]
    fn ordinary_refresh_starts_after_the_selected_server_occurrence() {
        let current = queue(vec![item("playing", 7), item("old", 8)], 0, true);
        let next = queue(
            vec![item("past", 40), item("playing", 41), item("future", 42)],
            1,
            true,
        );
        let (updated, selected, next_id) = refresh_radio(&current, 0, &next, 70).unwrap();
        assert_eq!(selected, 0);
        assert_eq!(
            updated
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["playing", "future"]
        );
        assert_eq!(updated.items[1].endpoint["watchEndpoint"]["index"], 70);
        assert_eq!(next_id, 71);
    }

    #[test]
    fn dynamic_compaction_keeps_the_current_occurrence_and_bounded_past() {
        let items: Vec<Item> = (0..100)
            .map(|index| item(&index.to_string(), index))
            .collect();
        let dynamic = queue(items, 80, true);
        let (compacted, index) = compact_queue(dynamic, 80, RADIO_HISTORY);
        assert_eq!(index, RADIO_HISTORY);
        assert_eq!(compacted.selected, RADIO_HISTORY);
        assert_eq!(compacted.items.len(), 60);
        assert_eq!(compacted.items[index].id, "80");
    }

    #[test]
    fn queue_metadata_round_trips_in_ui_camel_case_and_old_items_default_cleanly() {
        let mut entry = item("song", 2);
        entry.manual = true;
        entry.queue_key = Some("occurrence-2".into());
        entry.shuffle_order = Some(4);
        entry.queue_position = Some(12);
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value["manual"], true);
        assert_eq!(value["queueKey"], "occurrence-2");
        assert_eq!(value["shuffleOrder"], 4);
        assert_eq!(value["queuePosition"], 12);
        let decoded: Item = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.queue_key.as_deref(), Some("occurrence-2"));

        let old: Item = serde_json::from_value(json!({
            "id":"old","title":"old","subtitle":"","image":"","kind":"song",
            "endpoint":{},"play":null,"duration":"","selected":false
        }))
        .unwrap();
        assert!(!old.manual);
        assert_eq!(old.queue_position, None);
    }

    #[test]
    fn list_mutations_preserve_the_selected_occurrence_and_exclusions() {
        let original = queue(
            vec![item("a", 0), item("b", 1), item("c", 2), item("d", 3)],
            1,
            false,
        );
        let (removed, selected) = remove_many_queued(&original, 1, &[0, 1, 2, 2, 99]);
        assert_eq!(selected, 0);
        assert_eq!(
            removed
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "d"]
        );
        assert_eq!(removed.excluded, ["a", "c"]);
        let moved = move_queued(&original, 1, 3, 2, "new-key".into());
        assert_eq!(moved.items[2].id, "d");
        assert!(moved.items[2].manual);
    }

    #[test]
    fn enqueue_and_remove_preserve_occurrence_keys_and_manual_repeats() {
        let original = queue(vec![item("a", 0), item("b", 1)], 0, false);
        let mut repeated = item("a", 7);
        repeated.manual = true;
        repeated.queue_key = Some("repeat-existing".into());
        let queued = insert_queued(&original, 0, repeated, true, "repeat-new".into());
        assert_eq!(queued.items[1].id, "a");
        assert_eq!(queued.items[1].queue_key.as_deref(), Some("repeat-new"));
        assert!(queued.items[1].manual);

        let (unchanged, selected) = remove_queued(&queued, 0, 0);
        assert_eq!(selected, 0);
        assert_eq!(unchanged.items.len(), queued.items.len());
        let (removed, selected) = remove_queued(&queued, 0, 2);
        assert_eq!(selected, 0);
        assert_eq!(
            removed
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "a"]
        );
        assert_eq!(removed.excluded, ["b"]);
    }

    #[test]
    fn shuffle_only_changes_the_unplayed_tail_and_can_be_reversed() {
        let original = queue(
            vec![item("a", 0), item("b", 1), item("c", 2), item("d", 3)],
            1,
            false,
        );
        let shuffled = shuffle_queue(&original, 1, |_| 0);
        assert_eq!(
            shuffled
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "d", "c"]
        );
        let restored = shuffle_queue(&shuffled, 1, |_| 0);
        assert_eq!(
            restored
                .items
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "d"]
        );
    }
}
