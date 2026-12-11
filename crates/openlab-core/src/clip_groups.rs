use crate::{Clip, Frame, MAX_TIMELINE_FRAMES, Session, Track, Uuid};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;

/// Clipboard snapshot with starts relative to the earliest clip and rows relative
/// to the topmost selected track.
pub struct ClipBatch(Vec<(usize, Clip)>);

impl ClipBatch {
    pub fn count(&self) -> usize {
        self.0.len()
    }
}

pub struct ClipPlacement {
    pub source_row: usize,
    pub source_clip: usize,
    pub target_row: usize,
    pub start: Frame,
}

impl Session {
    pub fn copy_clips(&self, ids: &[Uuid]) -> Result<ClipBatch> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        let mut clips: Vec<_> = self
            .tracks
            .iter()
            .enumerate()
            .flat_map(|(row, track)| {
                track
                    .clips
                    .iter()
                    .filter(|clip| ids.contains(&clip.id))
                    .map(move |clip| (row, clip.clone()))
            })
            .collect();
        ensure!(clips.len() == ids.len(), "A selected clip is missing");
        let top = clips.first().context("Select one or more audio clips")?.0;
        let first = clips.iter().map(|(_, clip)| clip.start).min().unwrap();
        for (row, clip) in &mut clips {
            *row -= top;
            clip.start -= first;
        }
        Ok(ClipBatch(clips))
    }

    pub fn paste_clips(
        &mut self,
        batch: &ClipBatch,
        destination: Uuid,
        start: Frame,
    ) -> Result<Vec<Uuid>> {
        let target = self.audio_slot(destination)?;
        let pending: Vec<_> = batch
            .0
            .iter()
            .map(|(offset, clip)| {
                let row = target + offset;
                self.check_audio_row(row)?;
                let at = start
                    .checked_add(clip.start)
                    .context("Clip exceeds the RIFF timeline limit")?;
                Ok((row, self.pasted_clip(clip, at)?))
            })
            .collect::<Result<_>>()?;
        let mut pasted = Vec::with_capacity(pending.len());
        for (row, clip) in pending {
            pasted.push(clip.id);
            self.tracks[row].clips.push(clip);
        }
        Ok(pasted)
    }

    pub(super) fn pasted_clip(&self, source: &Clip, start: Frame) -> Result<Clip> {
        let asset = self
            .assets
            .get(&source.asset)
            .context("Copied source audio is unavailable")?;
        ensure!(
            source
                .processed
                .is_none_or(|render| self.assets.contains_key(&render.asset)),
            "Copied processed audio is unavailable"
        );
        ensure!(
            start
                .checked_add(source.frames(asset))
                .is_some_and(|end| end <= MAX_TIMELINE_FRAMES),
            "Clip exceeds the RIFF timeline limit"
        );
        Ok(Clip {
            id: Uuid::new_v4(),
            start,
            take: None,
            ..source.clone()
        })
    }

    pub(super) fn audio_slot(&self, id: Uuid) -> Result<usize> {
        let row = self
            .tracks
            .iter()
            .position(|track| track.id == id)
            .context("Destination track is missing")?;
        self.check_audio_row(row)?;
        Ok(row)
    }

    fn check_audio_row(&self, row: usize) -> Result<()> {
        ensure!(
            self.tracks.get(row).is_some_and(Track::accepts_audio),
            "The destination needs an unfrozen audio track for each selected lane"
        );
        Ok(())
    }

    /// Use one time delta for the whole drag, clamped by its earliest start and
    /// latest end. The same plan drives the preview and the committed edit.
    pub fn clip_move_plan(
        &self,
        ids: &[Uuid],
        anchor: Uuid,
        destination: Uuid,
        start: Frame,
    ) -> Result<Vec<ClipPlacement>> {
        let ids: BTreeSet<_> = ids.iter().copied().collect();
        ensure!(ids.contains(&anchor), "Drag a selected clip");
        let (anchor_row, anchor_start) = self
            .tracks
            .iter()
            .enumerate()
            .find_map(|(row, track)| {
                track
                    .clips
                    .iter()
                    .find(|clip| clip.id == anchor)
                    .map(|clip| (row, clip.start))
            })
            .context("Clip is missing")?;
        let lane_delta = self.audio_slot(destination)? as isize - anchor_row as isize;
        let mut earliest = MAX_TIMELINE_FRAMES;
        let mut latest = 0;
        let mut found = 0;
        let mut placements = Vec::new();
        for (row, track) in self.tracks.iter().enumerate() {
            // A vertical move carries each selected take's alternates along.
            let linked: BTreeSet<_> = if lane_delta == 0 {
                BTreeSet::new()
            } else {
                track
                    .clips
                    .iter()
                    .filter(|clip| ids.contains(&clip.id))
                    .filter_map(|clip| clip.take.map(|take| take.group))
                    .collect()
            };
            for (index, clip) in track.clips.iter().enumerate() {
                let selected = ids.contains(&clip.id);
                if !selected && !clip.take.is_some_and(|take| linked.contains(&take.group)) {
                    continue;
                }
                found += usize::from(selected);
                ensure!(
                    track.accepts_audio(),
                    "Unfreeze selected tracks to move their clips"
                );
                let target = row
                    .checked_add_signed(lane_delta)
                    .context("The selection extends above the first track")?;
                self.check_audio_row(target)?;
                earliest = earliest.min(clip.start);
                latest = latest.max(clip.start + clip.frames(&self.assets[&clip.asset]));
                placements.push(ClipPlacement {
                    source_row: row,
                    source_clip: index,
                    target_row: target,
                    start: clip.start,
                });
            }
        }
        ensure!(found == ids.len(), "A selected clip is missing");
        let delta = (start.min(MAX_TIMELINE_FRAMES) as i64 - anchor_start as i64)
            .clamp(-(earliest as i64), (MAX_TIMELINE_FRAMES - latest) as i64);
        for item in &mut placements {
            item.start = (item.start as i64 + delta) as Frame;
        }
        Ok(placements)
    }

    pub fn move_clips(
        &mut self,
        ids: &[Uuid],
        anchor: Uuid,
        destination: Uuid,
        start: Frame,
    ) -> Result<()> {
        let plan = self.clip_move_plan(ids, anchor, destination, start)?;
        self.apply_clip_move(plan);
        Ok(())
    }

    pub(super) fn apply_clip_move(&mut self, plan: Vec<ClipPlacement>) {
        if plan.iter().all(|item| item.source_row == item.target_row) {
            for item in plan {
                self.tracks[item.source_row].clips[item.source_clip].start = item.start;
            }
            return;
        }
        let mut moved_ids = BTreeSet::new();
        let mut moved = Vec::with_capacity(plan.len());
        for item in plan {
            let mut clip = self.tracks[item.source_row].clips[item.source_clip].clone();
            clip.start = item.start;
            moved_ids.insert(clip.id);
            moved.push((item.target_row, clip));
        }
        for track in &mut self.tracks {
            track.clips.retain(|clip| !moved_ids.contains(&clip.id));
        }
        for (row, clip) in moved {
            self.tracks[row].clips.push(clip);
        }
    }
}
