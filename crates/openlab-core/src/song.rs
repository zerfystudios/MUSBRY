use crate::{Frame, MAX_TIMELINE_FRAMES, Note, Track, TrackKind, valid_name};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct SongSection {
    pub frame: Frame,
    pub title: String,
    pub chords: String,
    pub lyrics: String,
}

impl SongSection {
    pub(crate) fn validate(&self) -> Result<()> {
        valid_name(&self.title)?;
        ensure!(
            self.frame <= MAX_TIMELINE_FRAMES,
            "Section exceeds timeline limit"
        );
        for (text, limit) in [(&self.chords, 4096), (&self.lyrics, 32768)] {
            ensure!(
                text.len() <= limit
                    && text
                        .chars()
                        .all(|c| !c.is_control() || "\n\r\t".contains(c)),
                "Invalid song section text or size"
            );
        }
        Ok(())
    }
}

pub fn song_sheet(name: &str, sections: &[SongSection], rate: u32) -> String {
    let mut text = format!("{name}\n");
    for section in sections {
        let ms = section.frame * 1000 / u64::from(rate);
        writeln!(
            text,
            "\n[{:02}:{:02}.{:03}] {}",
            ms / 60000,
            ms / 1000 % 60,
            ms % 1000,
            section.title
        )
        .unwrap();
        for field in [&section.chords, &section.lyrics] {
            if !field.is_empty() {
                writeln!(text, "{field}").unwrap();
            }
        }
    }
    text
}

/// Original four-bar arrangement at 120 BPM. All pitches, rhythm and dynamics remain editable.
pub fn night_drive(rate: u32) -> (Vec<Track>, Vec<SongSection>) {
    let mut tracks: Vec<_> = [
        ("Pocket drums", TrackKind::Drums, -4.0, 0.0),
        ("Sub bass", TrackKind::Synth, -3.0, 0.0),
        ("Glass keys", TrackKind::Synth, -9.0, -0.23),
        ("Afterglow lead", TrackKind::Synth, -5.0, 0.28),
    ]
    .into_iter()
    .map(|(name, kind, gain_db, pan)| {
        let mut track = Track::new(name.into());
        track.kind = kind;
        track.gain_db = gain_db;
        track.pan = pan;
        track
    })
    .collect();
    let at = |step: u64| step * u64::from(rate) / 8;
    let mut add = |lane: usize, start: u64, steps: u64, key: u8, velocity: u8| {
        tracks[lane].notes.push(Note {
            start: at(start),
            frames: at(start + steps) - at(start),
            key,
            velocity,
            drum_pitch: None,
        });
    };
    for (bar, (bass, chord)) in [
        (38, [57, 60, 64, 65]),
        (34, [53, 57, 60, 62]),
        (41, [57, 60, 64, 67]),
        (36, [55, 59, 62, 64]),
    ]
    .into_iter()
    .enumerate()
    {
        let base = bar as u64 * 16;
        for (step, key, vel) in [
            (0, 36, 116),
            (4, 38, 104),
            (7, 36, 93),
            (10, 36, 108),
            (12, 38, 112),
        ] {
            add(0, base + step, 1, key, vel);
        }
        for step in (0..16).step_by(2) {
            add(0, base + step, 1, 42, if step % 4 == 0 { 71 } else { 90 });
        }
        for (step, len, octave) in [(0, 5, 0), (7, 2, 12), (10, 4, 0)] {
            add(1, base + step, len, bass + octave, 108);
        }
        for &note in &chord {
            add(2, base + 2, 5, note, 88);
            add(2, base + 10, 4, note, 72);
        }
        for (step, idx, duration) in [(3, 2, 2), (6, 1, 2), (9, 3, 3), (14, 0, 2)] {
            add(3, base + step, duration, chord[idx] + 12, 92);
        }
    }
    let sections = [
        (0, "Opening", "Dm9  |  Bbmaj9"),
        (32, "Lift", "Fmaj9  |  Cmaj9"),
    ]
    .map(|(step, title, chords)| SongSection {
        frame: at(step),
        title: title.into(),
        chords: chords.into(),
        lyrics: String::new(),
    });
    (tracks, sections.into())
}
