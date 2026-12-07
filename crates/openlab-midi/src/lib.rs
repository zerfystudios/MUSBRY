#![forbid(unsafe_code)]

use anyhow::{Context, Result, ensure};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind,
    num::{u4, u7, u15, u24, u28},
};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES, Note, Session, Track, TrackKind, release_frames};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::Read,
    path::Path,
};
use tempfile::NamedTempFile;

const MAX_FILE: u64 = 16 * 1024 * 1024;
const PPQ: u16 = 9_600;
const US_PER_BEAT: u32 = 500_000;

pub fn import(path: &Path, rate: u32, origin: Frame) -> Result<Vec<Track>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_FILE,
        "MIDI file exceeds the import size limit"
    );
    let default_name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("MIDI");
    parse(&bytes, rate, origin, default_name)
}

fn parse(bytes: &[u8], rate: u32, origin: Frame, default_name: &str) -> Result<Vec<Track>> {
    let smf = Smf::parse(bytes).context("Read Standard MIDI File")?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        anyhow::bail!("SMPTE-timed MIDI is currently unsupported");
    };
    ensure!(
        ppq.as_int() > 0 && smf.header.format != Format::Sequential,
        "Use MIDI format 0 or 1 with metrical timing"
    );
    let mut tempos = BTreeMap::from([(0, US_PER_BEAT)]);
    for events in &smf.tracks {
        let mut tick = 0_u64;
        for event in events {
            tick += u64::from(event.delta.as_int());
            if let TrackEventKind::Meta(MetaMessage::Tempo(tempo)) = event.kind {
                ensure!(tempo.as_int() > 0, "Invalid zero MIDI tempo");
                tempos.insert(tick, tempo.as_int());
            }
        }
    }
    let mut markers = Vec::with_capacity(tempos.len());
    let (mut previous, mut accumulated, mut tempo) = (0, 0_u128, US_PER_BEAT);
    for (tick, next) in tempos {
        accumulated += u128::from(tick - previous) * u128::from(tempo);
        markers.push((tick, accumulated, next));
        previous = tick;
        tempo = next;
    }
    let at_frame = |tick| -> Result<Frame> {
        let slot = markers.partition_point(|&(start, _, _)| start <= tick) - 1;
        let (base, micros, tempo) = markers[slot];
        let micros = micros + u128::from(tick - base) * u128::from(tempo);
        let samples = micros * u128::from(rate) / (1_000_000 * u128::from(ppq.as_int()));
        Frame::try_from(samples)?
            .checked_add(origin)
            .context("MIDI timestamp overflow")
    };

    let mut tracks = Vec::new();
    for (index, events) in smf.tracks.iter().enumerate() {
        let mut open = BTreeMap::<(u8, u8), VecDeque<(u64, u8)>>::new();
        let mut notes = BTreeMap::<u8, Vec<Note>>::new();
        let mut name = None;
        let mut tick = 0_u64;
        for event in events {
            tick += u64::from(event.delta.as_int());
            match event.kind {
                TrackEventKind::Meta(MetaMessage::TrackName(bytes)) => {
                    name = std::str::from_utf8(bytes).ok()
                }
                TrackEventKind::Midi { channel, message } => {
                    let channel = channel.as_int();
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            open.entry((channel, key.as_int()))
                                .or_default()
                                .push_back((tick, vel.as_int()));
                        }
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            if let Some((on, velocity)) = open
                                .get_mut(&(channel, key.as_int()))
                                .and_then(VecDeque::pop_front)
                            {
                                let start = at_frame(on)?;
                                ensure!(
                                    start < MAX_TIMELINE_FRAMES - release_frames(rate),
                                    "MIDI starts past the timeline limit"
                                );
                                let end = at_frame(tick)?.max(start + 1);
                                ensure!(
                                    end <= MAX_TIMELINE_FRAMES - release_frames(rate),
                                    "MIDI extends past the timeline limit"
                                );
                                notes.entry(channel).or_default().push(Note {
                                    start,
                                    frames: end - start,
                                    key: key.as_int(),
                                    velocity,
                                    drum_pitch: None,
                                });
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        for (channel, mut notes) in notes {
            notes.sort_unstable_by_key(|note| (note.start, note.key));
            let source_name: String = name
                .unwrap_or(default_name)
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
            let mut track = Track::new(format!(
                "{} {} · Ch {}",
                source_name.trim(),
                index + 1,
                channel + 1
            ));
            track.kind = if channel == 9 {
                TrackKind::Drums
            } else {
                TrackKind::Synth
            };
            track.notes = notes;
            tracks.push(track);
        }
    }
    ensure!(!tracks.is_empty(), "MIDI file has no complete notes");
    Ok(tracks)
}

pub fn export(session: &Session, path: &Path) -> Result<()> {
    session.validate()?;
    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(u15::new(PPQ)),
    ));
    let tempo = (60_000_000 + session.tempo_bpm / 2) / session.tempo_bpm;
    let mut conductor = vec![event(
        0,
        TrackEventKind::Meta(MetaMessage::Tempo(u24::new(tempo))),
    )];
    if let Some(key) = session.key {
        const SIGNATURE: [i8; 12] = [0, -5, 2, -3, 4, -1, 6, 1, -4, 3, -2, 5];
        let minor = key.mode == openlab_core::KeyMode::Minor;
        let major_root = (usize::from(key.root) + 3 * usize::from(minor)) % 12;
        conductor.push(event(
            0,
            TrackEventKind::Meta(MetaMessage::KeySignature(SIGNATURE[major_root], minor)),
        ));
    }
    conductor.push(event(0, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
    smf.tracks.push(conductor);
    let divisor = u64::from(session.sample_rate) * u64::from(tempo);
    let frame_to_tick = |frame: Frame| (frame * u64::from(PPQ) * 1_000_000 + divisor / 2) / divisor;
    for track in session
        .tracks
        .iter()
        .filter(|track| !track.notes.is_empty())
    {
        let channel = u4::new(if track.kind == TrackKind::Drums { 9 } else { 0 });
        let mut notes = Vec::with_capacity(track.notes.len() * 2);
        for note in &track.notes {
            let start = frame_to_tick(note.start);
            notes.push((start, true, note));
            notes.push((
                frame_to_tick(note.start + note.frames).max(start + 1),
                false,
                note,
            ));
        }
        notes.sort_by_key(|event| (event.0, event.1, event.2.key));
        let mut events = vec![event(
            0,
            TrackEventKind::Meta(MetaMessage::TrackName(track.name.as_bytes())),
        )];
        let mut previous = 0;
        for (tick, on, note) in notes {
            let mut delta = tick - previous;
            while delta > 0x0fff_ffff {
                events.push(event(
                    0x0fff_ffff,
                    TrackEventKind::Meta(MetaMessage::Text(b"")),
                ));
                delta -= 0x0fff_ffff;
            }
            let key = u7::new(note.key);
            let message = if on {
                MidiMessage::NoteOn {
                    key,
                    vel: u7::new(note.velocity),
                }
            } else {
                MidiMessage::NoteOff {
                    key,
                    vel: u7::new(0),
                }
            };
            events.push(event(
                delta as u32,
                TrackEventKind::Midi { channel, message },
            ));
            previous = tick;
        }
        events.push(event(0, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
        smf.tracks.push(events);
    }
    ensure!(
        smf.tracks.len() > 1,
        "The project has no MIDI notes to export"
    );
    ensure!(
        smf.tracks.len() <= u16::MAX as usize,
        "Too many tracks for the SMF header"
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut stage = NamedTempFile::new_in(parent)?;
    smf.write_std(&mut stage)?;
    stage.as_file().sync_all()?;
    stage
        .persist_noclobber(path)
        .with_context(|| format!("Save a new MIDI file at {}", path.display()))?;
    Ok(())
}

fn event(delta: u32, kind: TrackEventKind<'_>) -> TrackEvent<'_> {
    TrackEvent {
        delta: u28::new(delta),
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn midi_event(delta: u32, channel: u8, on: bool) -> TrackEvent<'static> {
        let key = u7::new(60);
        let vel = u7::new(if on { 92 } else { 0 });
        event(
            delta,
            TrackEventKind::Midi {
                channel: u4::new(channel),
                message: MidiMessage::NoteOn { key, vel },
            },
        )
    }

    #[test]
    fn tempo_changes_and_percussion_channels_map_to_real_frames() {
        let mut smf = Smf::new(Header::new(
            Format::Parallel,
            Timing::Metrical(u15::new(480)),
        ));
        smf.tracks.push(vec![
            event(
                0,
                TrackEventKind::Meta(MetaMessage::Tempo(u24::new(500_000))),
            ),
            event(
                480,
                TrackEventKind::Meta(MetaMessage::Tempo(u24::new(1_000_000))),
            ),
            event(0, TrackEventKind::Meta(MetaMessage::EndOfTrack)),
        ]);
        smf.tracks.push(vec![
            midi_event(240, 0, true),
            midi_event(240, 9, true),
            midi_event(240, 0, false),
            midi_event(240, 9, false),
            event(0, TrackEventKind::Meta(MetaMessage::EndOfTrack)),
        ]);
        let mut bytes = Vec::new();
        smf.write_std(&mut bytes).unwrap();
        let tracks = parse(&bytes, 48_000, 480, "Tempo test").unwrap();
        assert_eq!(tracks[0].kind, TrackKind::Synth);
        assert_eq!(
            tracks[0].notes[0],
            Note {
                start: 12_480,
                frames: 36_000,
                key: 60,
                velocity: 92,
                drum_pitch: None,
            }
        );
        assert_eq!(tracks[1].kind, TrackKind::Drums);
        assert_eq!(tracks[1].notes[0].start, 24_480);
        assert_eq!(tracks[1].notes[0].frames, 48_000);
        assert!(parse(b"broken MIDI", 48_000, 0, "Invalid").is_err());
    }

    #[test]
    fn exported_notes_round_trip_within_midi_tick_precision() {
        let temp = tempfile::TempDir::new().unwrap();
        let path = temp.path().join("Example.mid");
        let mut session = Session::new("MIDI".into(), 48_000).unwrap();
        session.tempo_bpm = 137;
        session.key = Some(openlab_core::MusicalKey {
            root: 4,
            mode: openlab_core::KeyMode::Minor,
        });
        let mut track = Track::new("Keys".into());
        track.kind = TrackKind::Synth;
        track.notes.push(Note {
            start: 1111,
            frames: 5_013,
            key: 72,
            velocity: 105,
            drum_pitch: None,
        });
        session.tracks.push(track);
        export(&session, &path).unwrap();
        assert!(export(&session, &path).is_err());
        let bytes = std::fs::read(&path).unwrap();
        let midi = Smf::parse(&bytes).unwrap();
        assert_eq!(
            midi.tracks[0][0].kind,
            TrackEventKind::Meta(MetaMessage::Tempo(u24::new(437_956)))
        );
        assert_eq!(
            midi.tracks[0][1].kind,
            TrackEventKind::Meta(MetaMessage::KeySignature(1, true))
        );
        let round_trip = import(&path, 48_000, 0).unwrap();
        let note = round_trip[0].notes[0];
        assert_eq!((note.key, note.velocity), (72, 105));
        assert!(note.start.abs_diff(1111) <= 2 && note.frames.abs_diff(5_013) <= 3);
    }
}
