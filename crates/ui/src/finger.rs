//! Where the finger of a back gesture is in each frame. Android reports it once a refresh, from
//! its own thread and close to the moment a frame begins, so a page that took each report as it
//! came would stand still in one frame and move twice as far in the next.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How long before the frame the finger is looked up, as gpui-mobile does for touches.
const LATENCY: Duration = Duration::from_millis(5);
/// How long without a report means that the finger rests.
const REST: Duration = Duration::from_millis(34);
/// The reports kept, enough for the two around the time a frame looks up.
const KEPT: usize = 4;

/// The latest reports of one back gesture: how far along it is, from 0 to 1.
#[derive(Default)]
pub(crate) struct Finger {
    /// Oldest first.
    reports: VecDeque<(Instant, f32)>,
    shown: Option<f32>,
}

impl Finger {
    /// Takes in where the finger was at `time`.
    pub fn report(&mut self, time: Instant, progress: f32) {
        // The system can report twice in one refresh, and the later one counts.
        if let Some((last, held)) = self.reports.back_mut()
            && time <= *last
        {
            *held = progress;
            return;
        }
        if self.reports.len() == KEPT {
            self.reports.pop_front();
        }
        self.reports.push_back((time, progress));
    }

    /// Where the finger is in the frame drawn for `frame`. `None` before the first report.
    pub fn at(&mut self, frame: Instant) -> Option<f32> {
        self.shown = Some(self.look_up(frame.checked_sub(LATENCY)?)?);
        self.shown
    }

    /// Whether the finger has moved further than the last frame showed.
    pub fn is_behind(&self) -> bool {
        self.reports.back().map(|(_, progress)| *progress) != self.shown
    }

    fn look_up(&self, at: Instant) -> Option<f32> {
        let (newest, last) = *self.reports.back()?;
        let after = self.reports.iter().position(|(time, _)| *time > at);
        let (from, to, at) = match after {
            Some(0) => return Some(self.reports[0].1),
            Some(after) => (self.reports[after - 1], self.reports[after], at),
            // The report for this refresh is still on its way, so the finger is taken to go on as
            // it did, for half the time between two reports at most.
            None => {
                let Some(before) = self.reports.iter().rev().nth(1).copied() else {
                    return Some(last);
                };
                let apart = newest.duration_since(before.0);
                if at.duration_since(newest) > REST || apart > REST {
                    return Some(last);
                }
                (before, (newest, last), at.min(newest + apart / 2))
            }
        };
        let part = at.duration_since(from.0).as_secs_f32()
            / to.0.duration_since(from.0).as_secs_f32().max(f32::EPSILON);
        Some((from.1 + (to.1 - from.1) * part).clamp(0., 1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_nanos(8_333_333);

    #[test]
    fn a_steady_finger_moves_the_page_evenly_when_reports_miss_their_frame() {
        let start = Instant::now();
        let mut finger = Finger::default();
        let mut late = None;
        let mut shown = Vec::new();
        for n in 0..40u32 {
            let refresh = start + FRAME * n;
            if let Some((time, progress)) = late.take() {
                finger.report(time, progress);
            }
            let report = (refresh, n as f32 * 0.02);
            match n % 3 {
                0 => late = Some(report),
                _ => finger.report(report.0, report.1),
            }
            shown.extend(finger.at(refresh));
        }
        for pair in shown[4..].windows(2) {
            assert!((pair[1] - pair[0] - 0.02).abs() < 0.001, "{shown:?}");
        }
    }

    #[test]
    fn a_finger_that_rests_ends_up_where_it_is() {
        let start = Instant::now();
        let mut finger = Finger::default();
        finger.report(start, 0.);
        finger.report(start + FRAME, 0.1);
        let mut frame = 1;
        while finger.is_behind() {
            finger.at(start + FRAME * frame);
            frame += 1;
            assert!(frame < 10, "still behind after {frame} frames");
        }
        assert_eq!(finger.shown, Some(0.1));
    }
}
