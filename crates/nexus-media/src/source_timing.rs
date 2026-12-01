//! Input/output association without assuming output order or rewriting media timestamps.
#[cfg(feature = "ffmpeg")]
use std::time::Instant;

/// Transport-clock observations for one admitted decoder input. Raw RTP timestamps
/// may wrap or repeat; the generation distinguishes decoder session resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceTiming {
    /// Monotonic decoder-input ID, independent of repeating/wrapping RTP timestamps.
    pub input_id: u64,
    pub generation: u32,
    pub rtp_timestamp: u32,
    pub first_packet_ms: u64,
    pub complete_ms: u64,
    pub emitted_ms: u64,
}

#[cfg(feature = "ffmpeg")]
#[derive(Clone, Copy)]
pub(crate) struct DecodeStamp {
    pub source: Option<SourceTiming>,
    pub received: Instant,
    pub submitted: Instant,
}

/// Fixed retention; eviction loses metadata, never compressed/decoded pictures.
#[cfg(feature = "ffmpeg")]
pub(crate) struct StampTable {
    slots: [Option<(usize, DecodeStamp)>; 128],
    next: usize,
}

#[cfg(feature = "ffmpeg")]
impl Default for StampTable {
    fn default() -> Self {
        Self {
            slots: [None; 128],
            next: 1,
        }
    }
}

#[cfg(feature = "ffmpeg")]
impl StampTable {
    pub fn insert(&mut self, stamp: DecodeStamp) -> Option<usize> {
        let token = self.next;
        // Do not reuse tokens on wrap: old asynchronous output must never match
        // a newer input. Exhaustion degrades to unknown metadata.
        self.next = token.checked_add(1)?;
        self.slots[token % self.slots.len()] = Some((token, stamp));
        Some(token)
    }
    pub fn get(&self, token: usize) -> Option<DecodeStamp> {
        self.slots[token % self.slots.len()]
            .filter(|(key, _)| *key == token)
            .map(|(_, stamp)| stamp)
    }
    pub fn clear(&mut self) {
        self.slots.fill(None);
    }
}

#[cfg(all(test, feature = "ffmpeg"))]
mod tests {
    use super::*;
    fn stamp(rtp_timestamp: u32) -> DecodeStamp {
        let now = Instant::now();
        DecodeStamp {
            source: Some(SourceTiming {
                input_id: 1,
                generation: 1,
                rtp_timestamp,
                first_packet_ms: 0,
                complete_ms: 1,
                emitted_ms: 2,
            }),
            received: now,
            submitted: now,
        }
    }
    #[test]
    fn reorder_duplicates_rtp_wrap_and_eviction_do_not_change_identity() {
        let mut table = StampTable::default();
        let a = table.insert(stamp(u32::MAX)).unwrap();
        let b = table.insert(stamp(0)).unwrap();
        let c = table.insert(stamp(0)).unwrap();
        assert_eq!(table.get(c).unwrap().source.unwrap().rtp_timestamp, 0);
        assert_eq!(
            table.get(a).unwrap().source.unwrap().rtp_timestamp,
            u32::MAX
        );
        assert_eq!(table.get(b).unwrap().source.unwrap().rtp_timestamp, 0);
        for _ in 0..128 {
            table.insert(stamp(100));
        }
        assert!(table.get(a).is_none());
        assert!(table.get(0).is_none());
        let last = table.insert(stamp(500)).unwrap();
        table.clear();
        assert!(table.get(last).is_none());
        assert_ne!(table.insert(stamp(600)).unwrap(), last);
        table.next = usize::MAX;
        assert!(table.insert(stamp(700)).is_none());
        assert!(table.insert(stamp(700)).is_none());
    }
}
