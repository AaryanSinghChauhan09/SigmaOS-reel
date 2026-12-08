//! SigmaOS-reel — video reel/timeline editor model.
//!
//! Clip ordering, trim ranges, transitions, timeline duration,
//! export-plan rendering (ffmpeg concat), and validation.
//! Inspired by OpenShot/Kdenlive timeline conventions.

use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct VideoClip {
    pub path: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub transition_in: Option<Transition>,
    pub transition_out: Option<Transition>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Transition {
    Cut,
    Fade { secs: f64 },
    Dissolve { secs: f64 },
}

impl Transition {
    pub fn duration(&self) -> f64 {
        match self {
            Transition::Cut => 0.0,
            Transition::Fade { secs } | Transition::Dissolve { secs } => *secs,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineEntry {
    pub clip_index: usize,
    pub path: String,
    pub source_in: f64,
    pub source_out: f64,
    pub timeline_start: f64,
    pub timeline_end: f64,
}

#[derive(Debug, Default)]
pub struct ReelEditor {
    clips: Vec<VideoClip>,
}

impl ReelEditor {
    pub fn new() -> Self {
        Self { clips: Vec::new() }
    }

    pub fn add_clip(&mut self, path: &str, start: f64, end: f64) {
        self.clips.push(VideoClip {
            path: path.into(),
            start_secs: start,
            end_secs: end,
            transition_in: None,
            transition_out: None,
        });
    }

    pub fn add_clip_full(&mut self, clip: VideoClip) {
        self.clips.push(clip);
    }

    pub fn clips(&self) -> &[VideoClip] {
        &self.clips
    }

    pub fn clip_count(&self) -> usize {
        self.clips.len()
    }

    /// Remove clip at index.
    pub fn remove(&mut self, idx: usize) -> Option<VideoClip> {
        if idx < self.clips.len() {
            Some(self.clips.remove(idx))
        } else {
            None
        }
    }

    /// Move clip from `from` to `to`.
    pub fn move_clip(&mut self, from: usize, to: usize) -> bool {
        if from >= self.clips.len() || to >= self.clips.len() {
            return false;
        }
        let c = self.clips.remove(from);
        self.clips.insert(to, c);
        true
    }

    /// Trim clip: adjust in/out points (clamped).
    pub fn trim(&mut self, idx: usize, start: f64, end: f64) -> bool {
        let Some(c) = self.clips.get_mut(idx) else {
            return false;
        };
        if end <= start {
            return false;
        }
        c.start_secs = start.max(0.0);
        c.end_secs = end;
        true
    }

    /// Raw clip content duration sum (no transitions).
    pub fn total_duration(&self) -> f64 {
        self.clips
            .iter()
            .map(|c| (c.end_secs - c.start_secs).max(0.0))
            .sum()
    }

    /// Timeline duration accounting for transition overlaps:
    /// a transition of duration d between clips shortens the
    /// total by d (the outgoing clip's tail overlaps).
    pub fn timeline_duration(&self) -> f64 {
        let mut total = self.total_duration();
        for i in 0..self.clips.len().saturating_sub(1) {
            let t = self.clips[i]
                .transition_out
                .or(self.clips[i + 1].transition_in)
                .unwrap_or(Transition::Cut);
            total -= t
                .duration()
                .min(self.clips[i].end_secs - self.clips[i].start_secs);
        }
        total.max(0.0)
    }

    /// Validate: missing files, inverted ranges, zero-length clips.
    pub fn validate(&self) -> Vec<String> {
        let mut issues = Vec::new();
        for (i, c) in self.clips.iter().enumerate() {
            if !Path::new(&c.path).exists() {
                issues.push(format!("clip {i}: {} not found", c.path));
            }
            if c.end_secs <= c.start_secs {
                issues.push(format!(
                    "clip {i}: empty range {}..{}",
                    c.start_secs, c.end_secs
                ));
            }
        }
        issues
    }

    /// Build the timeline layout: sequential placement on the
    /// output timeline starting at 0.
    pub fn layout(&self) -> Vec<TimelineEntry> {
        let mut out = Vec::new();
        let mut t = 0.0;
        for (i, c) in self.clips.iter().enumerate() {
            let dur = (c.end_secs - c.start_secs).max(0.0);
            out.push(TimelineEntry {
                clip_index: i,
                path: c.path.clone(),
                source_in: c.start_secs,
                source_out: c.end_secs,
                timeline_start: t,
                timeline_end: t + dur,
            });
            t += dur;
        }
        out
    }

    /// ffmpeg concat-demuxer script for export.
    pub fn ffmpeg_concat(&self) -> String {
        let mut s = String::new();
        for c in &self.clips {
            s.push_str(&format!("file '{}'\n", c.path.replace('\'', "'\\''")));
            s.push_str(&format!(
                "inpoint {}\noutpoint {}\n",
                c.start_secs, c.end_secs
            ));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reel_editor_timeline_duration_aaa() {
        let mut reel = ReelEditor::new();
        reel.add_clip("intro.mp4", 0.0, 5.5);
        reel.add_clip("main.mp4", 10.0, 25.0);
        assert!((reel.total_duration() - 20.5).abs() < 1e-6);
        assert!((reel.timeline_duration() - 20.5).abs() < 1e-6);
    }

    #[test]
    fn transitions_shorten_timeline() {
        let mut reel = ReelEditor::new();
        reel.add_clip("a.mp4", 0.0, 10.0);
        reel.clips[0].transition_out = Some(Transition::Dissolve { secs: 1.5 });
        reel.add_clip("b.mp4", 0.0, 10.0);
        assert!((reel.timeline_duration() - 18.5).abs() < 1e-6);
    }

    #[test]
    fn layout_is_sequential() {
        let mut reel = ReelEditor::new();
        reel.add_clip("a.mp4", 0.0, 5.0);
        reel.add_clip("b.mp4", 2.0, 8.0);
        let l = reel.layout();
        assert_eq!(l[0].timeline_start, 0.0);
        assert_eq!(l[1].timeline_start, 5.0);
        assert_eq!(l[1].timeline_end, 11.0);
    }

    #[test]
    fn move_and_remove() {
        let mut reel = ReelEditor::new();
        reel.add_clip("a.mp4", 0.0, 1.0);
        reel.add_clip("b.mp4", 0.0, 1.0);
        assert!(reel.move_clip(0, 1));
        assert_eq!(reel.clips()[0].path, "b.mp4");
        assert!(reel.remove(0).is_some());
        assert_eq!(reel.clip_count(), 1);
    }
}
