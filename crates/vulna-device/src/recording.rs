//! The screen's recent past: every frame the browser painted, with the time it
//! was painted, and the screenshots taken when modules fired.

use std::{collections::VecDeque, sync::Arc};

use bytes::Bytes;

use crate::types::{RecordingInfo, ScreenshotInfo};

/// Bytes of JPEG frames kept before the oldest go.
pub const RECORDING_BUDGET: usize = 128 * 1024 * 1024;
/// Screenshots kept before the oldest go, by count and by size.
pub const MAX_SCREENSHOTS: usize = 300;
pub const SCREENSHOT_BUDGET: usize = 64 * 1024 * 1024;

/// One painted screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Unix milliseconds it was painted.
    pub at_ms: u64,
    pub jpeg: Bytes,
}

/// Which frame to pick around a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// What the screen showed then: the last frame painted at or before it.
    At,
    /// The last frame painted before it.
    Prev,
    /// The first frame painted after it.
    Next,
}

/// Frames in the order they were painted, within a byte budget.
#[derive(Debug)]
pub struct Recording {
    frames: VecDeque<Arc<Frame>>,
    bytes: usize,
    budget: usize,
}

impl Default for Recording {
    fn default() -> Self {
        Self::with_budget(RECORDING_BUDGET)
    }
}

impl Recording {
    #[must_use]
    pub fn with_budget(budget: usize) -> Self {
        Self {
            frames: VecDeque::new(),
            bytes: 0,
            budget,
        }
    }

    /// Adds a frame. One painted earlier than the newest (clocks can step
    /// back) is stamped with the newest's time, so the frames stay in order.
    pub fn push(&mut self, mut frame: Frame) -> Arc<Frame> {
        if let Some(last) = self.frames.back() {
            frame.at_ms = frame.at_ms.max(last.at_ms);
        }
        let frame = Arc::new(frame);
        self.bytes += frame.jpeg.len();
        self.frames.push_back(Arc::clone(&frame));
        while self.bytes > self.budget && self.frames.len() > 1 {
            if let Some(old) = self.frames.pop_front() {
                self.bytes -= old.jpeg.len();
            }
        }
        frame
    }

    #[must_use]
    pub fn pick(&self, at_ms: u64, pick: Pick) -> Option<Arc<Frame>> {
        let index = match pick {
            Pick::At => self
                .frames
                .partition_point(|f| f.at_ms <= at_ms)
                .checked_sub(1)?,
            Pick::Prev => self
                .frames
                .partition_point(|f| f.at_ms < at_ms)
                .checked_sub(1)?,
            Pick::Next => self.frames.partition_point(|f| f.at_ms <= at_ms),
        };
        self.frames.get(index).cloned()
    }

    #[must_use]
    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.frames.back().cloned()
    }

    #[must_use]
    pub fn info(&self) -> RecordingInfo {
        RecordingInfo {
            frames: u32::try_from(self.frames.len()).unwrap_or(u32::MAX),
            bytes: self.bytes as u64,
            from_ms: self.frames.front().map(|f| f.at_ms),
            to_ms: self.frames.back().map(|f| f.at_ms),
        }
    }
}

/// Screenshots, oldest first, within a count and a byte budget.
#[derive(Debug, Default)]
pub struct Screenshots {
    shots: VecDeque<(ScreenshotInfo, Bytes)>,
    bytes: usize,
    next_id: u64,
}

impl Screenshots {
    /// Keeps `jpeg` under a fresh id, which it writes into `info`.
    pub fn push(&mut self, mut info: ScreenshotInfo, jpeg: Bytes) -> ScreenshotInfo {
        self.next_id += 1;
        info.id = self.next_id;
        info.bytes = u32::try_from(jpeg.len()).unwrap_or(u32::MAX);
        self.bytes += jpeg.len();
        self.shots.push_back((info.clone(), jpeg));
        while self.shots.len() > 1
            && (self.shots.len() > MAX_SCREENSHOTS || self.bytes > SCREENSHOT_BUDGET)
        {
            if let Some((_, old)) = self.shots.pop_front() {
                self.bytes -= old.len();
            }
        }
        info
    }

    #[must_use]
    pub fn list(&self) -> Vec<ScreenshotInfo> {
        self.shots.iter().map(|(info, _)| info.clone()).collect()
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<Bytes> {
        self.shots
            .iter()
            .find(|(info, _)| info.id == id)
            .map(|(_, jpeg)| jpeg.clone())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.shots.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at_ms: u64, size: usize) -> Frame {
        Frame {
            at_ms,
            jpeg: Bytes::from(vec![0; size]),
        }
    }

    #[test]
    fn picks_frames_around_a_moment() {
        let mut rec = Recording::default();
        for at in [100, 200, 300] {
            rec.push(frame(at, 1));
        }
        let at = |t, pick| rec.pick(t, pick).map(|f| f.at_ms);
        assert_eq!(at(50, Pick::At), None, "nothing painted yet");
        assert_eq!(at(100, Pick::At), Some(100));
        assert_eq!(at(250, Pick::At), Some(200));
        assert_eq!(at(999, Pick::At), Some(300));
        assert_eq!(at(200, Pick::Prev), Some(100));
        assert_eq!(at(100, Pick::Prev), None);
        assert_eq!(at(200, Pick::Next), Some(300));
        assert_eq!(at(300, Pick::Next), None);
        assert_eq!(at(0, Pick::Next), Some(100));
    }

    #[test]
    fn keeps_to_its_budget_and_its_order() {
        let mut rec = Recording::with_budget(10);
        rec.push(frame(1, 4));
        rec.push(frame(2, 4));
        rec.push(frame(3, 4));
        let info = rec.info();
        assert_eq!((info.frames, info.bytes), (2, 8));
        assert_eq!((info.from_ms, info.to_ms), (Some(2), Some(3)));
        // A clock that steps back doesn't reorder the frames.
        rec.push(frame(1, 1));
        assert_eq!(rec.latest().unwrap().at_ms, 3);
        // A frame bigger than the budget still stays, alone.
        rec.push(frame(9, 50));
        assert_eq!(rec.info().frames, 1);
    }

    fn shot() -> ScreenshotInfo {
        ScreenshotInfo {
            id: 0,
            seq: 1,
            run_id: 1,
            request_ms: 0,
            at_ms: 0,
            method: "GET".into(),
            path: "/".into(),
            status: Some(500),
            tags: vec!["500".into()],
            bytes: 0,
        }
    }

    #[test]
    fn numbers_and_caps_screenshots() {
        let mut shots = Screenshots::default();
        let first = shots.push(shot(), Bytes::from_static(b"abc"));
        assert_eq!((first.id, first.bytes), (1, 3));
        assert_eq!(shots.get(1).as_deref(), Some(&b"abc"[..]));
        for _ in 0..MAX_SCREENSHOTS {
            shots.push(shot(), Bytes::from_static(b"x"));
        }
        assert_eq!(shots.len(), MAX_SCREENSHOTS);
        assert!(shots.get(1).is_none(), "the oldest went first");
        assert_eq!(shots.list().last().unwrap().id, MAX_SCREENSHOTS as u64 + 1);
    }
}
