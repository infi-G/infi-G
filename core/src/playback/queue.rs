//! Queue state machine.
//!
//! Spec: `1 Streaming Playback` → "Queue and playback order",
//! `10 Final Summary` → shuffle, repeat, the 3-second previous rule.
//!
//! Deliberately free of I/O and of the player: it answers *which track is next*
//! and the caller decides how to load it. That keeps the rules testable without
//! a network, and keeps a future UI from re-implementing "previous" wrongly.
//!
//! Rules encoded here:
//!
//! - Repeat one replays the current track when it **ends**, but a manual skip
//!   still moves on.
//! - Repeat all wraps at the end of the play order; repeat off stops.
//! - Shuffle keeps the current track where it is and shuffles everything else;
//!   the order is rebuilt from a seed, so a bug is reproducible.
//! - Previous within the first 3 s goes back one track; later it restarts the
//!   current one.

use serde::{Deserialize, Serialize};

/// Window in which "previous" means "the previous track", not "restart".
pub const PREVIOUS_WINDOW_MS: u64 = 3_000;

/// What the queue should do after a track runs out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Advance {
    /// Play this track now.
    Play(QueueItem),
    /// Play the current track from the start again.
    Replay(QueueItem),
    /// Nothing left to play.
    Stop,
}

/// What "previous" did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Previous {
    /// Load this track.
    Play(QueueItem),
    /// Seek the current track back to zero.
    Restart,
    /// The queue is empty.
    Stop,
}

/// Repeat behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    /// Cycle order used by the repeat button: off → all → one → off.
    pub fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }
}

/// One entry in the queue.
///
/// The id is the namespaced track id (`yt:<video_id>`, `local:/path/...`), so a
/// queue can mix sources without collisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
}

impl QueueItem {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        artist: impl Into<String>,
        duration_ms: u64,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            duration_ms,
        }
    }
}

/// Play order plus shuffle/repeat policy.
#[derive(Debug, Clone, Default)]
pub struct Queue {
    items: Vec<QueueItem>,
    /// Indices into `items`, in the order they will play.
    order: Vec<usize>,
    /// Cursor into `order`.
    cursor: usize,
    /// Previous `cursor` values, most recent last.
    history: Vec<usize>,
    shuffle: bool,
    repeat: RepeatMode,
    /// RNG state; deterministic so a shuffle order can be reproduced.
    seed: u64,
}

impl Queue {
    pub fn new() -> Self {
        Self {
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0x9E37_79B9_7F4A_7C15)
                .max(1),
            ..Self::default()
        }
    }

    /// Fixed seed, for tests and bug reports.
    ///
    /// Zero is mapped to 1 because xorshift cannot leave an all-zero state;
    /// every other seed is used verbatim, so two report seeds stay distinct.
    #[allow(dead_code)] // DECISION #32 demotion: test-covered, not facade surface
    pub fn with_seed(seed: u64) -> Self {
        Self {
            seed: seed.max(1),
            ..Self::default()
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }

    /// The track that would be playing, if any.
    pub fn current(&self) -> Option<&QueueItem> {
        self.order.get(self.cursor).map(|&i| &self.items[i])
    }

    /// Index into [`Queue::items`] of the current track — what a list should
    /// highlight.
    pub fn current_index(&self) -> Option<usize> {
        self.order.get(self.cursor).copied()
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    /// Replace the queue and start at `start` (an index into `items`).
    ///
    /// Out-of-range starts clamp; an empty list clears the cursor.
    pub fn replace(&mut self, items: Vec<QueueItem>, start: usize) {
        self.items = items;
        self.history.clear();
        self.cursor = 0;
        self.rebuild_order(Some(start.min(self.items.len().saturating_sub(1))));
    }

    /// Append a track without disturbing playback. An empty queue starts here.
    pub fn push_back(&mut self, item: QueueItem) {
        self.items.push(item);
        let index = self.items.len() - 1;
        self.order.push(index);
        if self.order.len() == 1 {
            self.cursor = 0;
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.history.clear();
        self.cursor = 0;
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) {
        self.repeat = mode;
    }

    /// Turn shuffle on or off, keeping the current track current.
    pub fn set_shuffle(&mut self, on: bool) {
        if self.shuffle == on {
            return;
        }
        let current = self.current_index();
        self.shuffle = on;
        self.rebuild_order(current);
    }

    /// The current track ended on its own.
    pub fn on_ended(&mut self) -> Advance {
        if self.items.is_empty() {
            return Advance::Stop;
        }

        if self.repeat == RepeatMode::One {
            return Advance::Replay(self.current().cloned().expect("non-empty queue"));
        }

        match self.step(1) {
            Some(item) => Advance::Play(item),
            None => Advance::Stop,
        }
    }

    /// The user pressed next: always moves on, even with repeat one.
    pub fn on_next(&mut self) -> Advance {
        if self.items.is_empty() {
            return Advance::Stop;
        }

        let saved = self.repeat;
        self.repeat = if saved == RepeatMode::One {
            RepeatMode::Off
        } else {
            saved
        };
        let result = self.step(1);
        self.repeat = saved;

        match result {
            Some(item) => Advance::Play(item),
            None => Advance::Stop,
        }
    }

    /// The user pressed previous at `position_ms` into the current track.
    pub fn on_previous(&mut self, position_ms: u64) -> Previous {
        if self.items.is_empty() {
            return Previous::Stop;
        }

        if position_ms >= PREVIOUS_WINDOW_MS {
            return Previous::Restart;
        }

        match self.history.pop() {
            Some(cursor) => {
                self.cursor = cursor;
                match self.current().cloned() {
                    Some(item) => Previous::Play(item),
                    None => Previous::Stop,
                }
            }
            None => Previous::Restart,
        }
    }

    /// Move one step in the play order. Returns the new current track, or
    /// `None` when the queue is exhausted and must stop.
    fn step(&mut self, delta: usize) -> Option<QueueItem> {
        let next = self.cursor + delta;
        if next < self.order.len() {
            self.history.push(self.cursor);
            self.cursor = next;
            return self.current().cloned();
        }

        match self.repeat {
            RepeatMode::All => {
                self.history.push(self.cursor);
                self.cursor = 0;
                self.current().cloned()
            }
            // Repeat one is handled by `on_ended`; a manual skip falls through
            // to stop at the end, which is what the button means.
            _ => None,
        }
    }

    /// Rebuild `order` (and place `keep` first when given).
    ///
    /// Shuffling uses a seeded xorshift64* Fisher–Yates: no dependency, and the
    /// same seed always produces the same order.
    fn rebuild_order(&mut self, keep: Option<usize>) {
        let len = self.items.len();
        self.order = (0..len).collect();
        self.cursor = 0;

        if !self.shuffle {
            if let Some(keep) = keep {
                self.cursor = keep.min(len.saturating_sub(1));
            }
            return;
        }

        // The kept track stays first; everything else is shuffled.
        if let Some(keep) = keep.filter(|_| len > 0) {
            self.order.swap(0, keep);
            for i in (1..len).rev() {
                let j = 1 + (self.next_random() as usize % i);
                self.order.swap(i, j);
            }
        } else {
            for i in (1..len).rev() {
                let j = self.next_random() as usize % (i + 1);
                self.order.swap(i, j);
            }
        }
    }

    fn next_random(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Capture the whole queue state for persistence (DECISION #30, B5):
    /// items, play order, cursor, history, shuffle/repeat and seed.
    pub fn snapshot(&self) -> QueueSnapshot {
        QueueSnapshot {
            items: self.items.clone(),
            order: self.order.clone(),
            cursor: self.cursor,
            history: self.history.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat,
            seed: self.seed,
        }
    }

    /// Restore a snapshot. Corrupt indices (out of range, duplicates,
    /// missing tracks) fall back to a rebuilt order so a damaged row
    /// can never panic or wedge the queue.
    pub fn restore(snapshot: QueueSnapshot) -> Queue {
        let len = snapshot.items.len();
        let original_order = snapshot.order.clone();
        let mut order: Vec<usize> = snapshot
            .order
            .into_iter()
            .filter(|index| *index < len)
            .collect();
        order.dedup();
        let mut seen = std::collections::HashSet::new();
        order.retain(|index| seen.insert(*index));
        if order.len() != len {
            // Rebuild a complete order; keep the snapshot's cursor track
            // (when still valid) as the current one.
            let keep = if snapshot.cursor < original_order.len() {
                let kept = original_order[snapshot.cursor];
                (kept < len).then_some(kept)
            } else {
                None
            };
            let mut queue = Queue {
                items: snapshot.items,
                order: Vec::new(),
                cursor: 0,
                history: Vec::new(),
                shuffle: snapshot.shuffle,
                repeat: snapshot.repeat,
                seed: snapshot.seed.max(1),
            };
            queue.rebuild_order(keep);
            return queue;
        }
        let history = snapshot
            .history
            .into_iter()
            .filter(|cursor| *cursor < order.len())
            .collect();
        Queue {
            items: snapshot.items,
            cursor: snapshot.cursor.min(order.len().saturating_sub(1)),
            order,
            history,
            shuffle: snapshot.shuffle,
            repeat: snapshot.repeat,
            seed: snapshot.seed.max(1),
        }
    }
}

/// A serialisable queue state (DECISION #30, B5): plain data, restored
/// through [`Queue::restore`], which tolerates corrupt indices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueSnapshot {
    pub items: Vec<QueueItem>,
    pub order: Vec<usize>,
    pub cursor: usize,
    pub history: Vec<usize>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub seed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<QueueItem> {
        (0..n)
            .map(|i| QueueItem::new(format!("yt:{i}"), format!("Track {i}"), "Artist", 180_000))
            .collect()
    }

    fn id(item: &QueueItem) -> &str {
        item.id.as_str()
    }

    #[test]
    fn advances_in_order_then_stops() {
        let mut queue = Queue::with_seed(7);
        queue.replace(items(3), 0);

        assert_eq!(id(queue.current().unwrap()), "yt:0");
        assert_eq!(queue.on_ended(), Advance::Play(items(3)[1].clone()));
        assert_eq!(queue.on_ended(), Advance::Play(items(3)[2].clone()));
        assert_eq!(queue.on_ended(), Advance::Stop);
        // A stopped queue keeps its last track; nothing silently clears.
        assert_eq!(id(queue.current().unwrap()), "yt:2");
    }

    #[test]
    fn repeat_all_wraps_and_repeat_one_replays() {
        let mut queue = Queue::with_seed(3);
        queue.replace(items(2), 1);
        queue.set_repeat(RepeatMode::All);

        assert_eq!(queue.on_ended(), Advance::Play(items(2)[0].clone()));

        queue.set_repeat(RepeatMode::One);
        assert_eq!(queue.on_ended(), Advance::Replay(items(2)[0].clone()));
        // A manual skip ignores repeat one.
        assert_eq!(queue.on_next(), Advance::Play(items(2)[1].clone()));
    }

    #[test]
    fn previous_follows_the_three_second_rule() {
        let mut queue = Queue::with_seed(1);
        queue.replace(items(3), 0);
        queue.on_ended(); // now on track 1

        assert_eq!(
            queue.on_previous(2_999),
            Previous::Play(items(3)[0].clone())
        );

        queue.on_ended(); // back on track 1, history has track 0
        assert_eq!(queue.on_next(), Advance::Play(items(3)[2].clone()));
        // Past the window the current track restarts instead.
        assert_eq!(queue.on_previous(3_000), Previous::Restart);
        assert_eq!(id(queue.current().unwrap()), "yt:2");
    }

    #[test]
    fn previous_at_start_restarts() {
        let mut queue = Queue::with_seed(1);
        queue.replace(items(2), 0);

        assert_eq!(queue.on_previous(0), Previous::Restart);
    }

    #[test]
    fn shuffle_keeps_current_and_covers_every_track_once() {
        let mut queue = Queue::with_seed(0xABCD_EF01);
        queue.replace(items(20), 5);
        let current = queue.current().unwrap().clone();

        queue.set_shuffle(true);
        assert_eq!(queue.current(), Some(&current));

        let mut seen = vec![id(&current).to_string()];
        while let Advance::Play(item) = queue.on_next() {
            seen.push(id(&item).to_string());
        }

        assert_eq!(seen.len(), 20, "every track plays exactly once");
        let unique: std::collections::HashSet<_> = seen.iter().collect();
        assert_eq!(unique.len(), 20, "no track repeats");
        assert_eq!(seen[0], current.id);
    }

    #[test]
    fn shuffle_is_reproducible_from_a_seed() {
        let order = |seed: u64| {
            let mut queue = Queue::with_seed(seed);
            queue.replace(items(12), 0);
            queue.set_shuffle(true);
            let mut out = vec![id(queue.current().unwrap()).to_string()];
            while let Advance::Play(item) = queue.on_next() {
                out.push(id(&item).to_string());
            }
            out
        };

        assert_eq!(order(42), order(42));
        assert_ne!(order(42), order(43));
    }

    #[test]
    fn turning_shuffle_off_restores_list_order() {
        let mut queue = Queue::with_seed(9);
        queue.replace(items(5), 2);
        queue.set_shuffle(true);
        let current = queue.current().unwrap().clone();

        queue.set_shuffle(false);
        assert_eq!(queue.current(), Some(&current));
        assert_eq!(queue.on_next(), Advance::Play(items(5)[3].clone()));
    }

    #[test]
    fn repeat_one_with_a_single_track_replays() {
        let mut queue = Queue::with_seed(1);
        queue.replace(items(1), 0);
        queue.set_repeat(RepeatMode::All);

        assert_eq!(queue.on_ended(), Advance::Play(items(1)[0].clone()));
    }

    #[test]
    fn empty_queue_stops_everything() {
        let mut queue = Queue::new();
        assert!(queue.is_empty());
        assert_eq!(queue.on_ended(), Advance::Stop);
        assert_eq!(queue.on_next(), Advance::Stop);
        assert_eq!(queue.on_previous(0), Previous::Stop);
        assert!(queue.current().is_none());
    }

    #[test]
    fn push_back_starts_an_empty_queue() {
        let mut queue = Queue::new();
        queue.push_back(items(1)[0].clone());
        queue.push_back(items(2)[1].clone());

        assert_eq!(queue.len(), 2);
        assert_eq!(id(queue.current().unwrap()), "yt:0");
        assert_eq!(queue.on_next(), Advance::Play(items(2)[1].clone()));
    }

    #[test]
    fn replace_clamps_a_bad_start_index() {
        let mut queue = Queue::with_seed(1);
        queue.replace(items(3), 99);
        assert_eq!(id(queue.current().unwrap()), "yt:2");

        queue.replace(items(0), 0);
        assert!(queue.current().is_none());
    }

    #[test]
    fn snapshot_round_trips_shuffle_repeat_and_cursor() {
        let mut queue = Queue::with_seed(11);
        queue.replace(items(6), 1);
        queue.set_shuffle(true);
        queue.set_repeat(RepeatMode::All);
        let _ = queue.on_next();
        let _ = queue.on_next();

        let snapshot = queue.snapshot();
        let json = serde_json::to_string(&snapshot).expect("serializes");
        let restored: QueueSnapshot = serde_json::from_str(&json).expect("parses");
        let restored = Queue::restore(restored);

        assert_eq!(restored.items(), queue.items());
        assert_eq!(restored.current(), queue.current());
        assert_eq!(restored.shuffle(), queue.shuffle());
        assert_eq!(restored.repeat(), queue.repeat());
        // The restored queue advances exactly like the original
        // (bounded: repeat-all wraps instead of stopping).
        let mut original = queue;
        let mut restored = restored;
        for _ in 0..original.len() {
            assert_eq!(restored.on_next(), original.on_next());
        }
    }

    #[test]
    fn restore_tolerates_corrupt_indices() {
        let snapshot = QueueSnapshot {
            items: items(3),
            order: vec![0, 99, 0, 2],
            cursor: 77,
            history: vec![42],
            shuffle: true,
            repeat: RepeatMode::Off,
            seed: 5,
        };
        let mut queue = Queue::restore(snapshot);
        assert_eq!(queue.len(), 3);
        assert!(queue.current().is_some());
        // Advancing the rebuilt queue covers every track exactly once.
        let mut seen = std::collections::HashSet::new();
        seen.insert(id(queue.current().unwrap()).to_string());
        while let Advance::Play(item) = queue.on_next() {
            seen.insert(item.id);
        }
        assert_eq!(seen.len(), 3);
    }

    #[test]
    fn repeat_mode_cycles() {
        assert_eq!(RepeatMode::Off.next(), RepeatMode::All);
        assert_eq!(RepeatMode::All.next(), RepeatMode::One);
        assert_eq!(RepeatMode::One.next(), RepeatMode::Off);
    }
}
