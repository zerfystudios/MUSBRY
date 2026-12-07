use crate::instrument::Voice;
use crate::{drums::Drum, finite_sample};
use anyhow::{Context, Result, ensure};
use openlab_core::{Frame, GainPoint, MAX_TIMELINE_FRAMES, TrackKind};
use openlab_dsp::{Processor, db_gain};
use openlab_project::{RecordingWav, RenderClip, Timeline, WavInput};
use std::path::Path;
use std::sync::Arc;
use tempfile::NamedTempFile;

pub(crate) const BLOCK: usize = 1024;

pub struct ExportReport {
    pub frames: Frame,
    pub sample_rate: u32,
    pub peak: f32,
}

pub fn export_wav(timeline: Timeline, path: &Path) -> Result<ExportReport> {
    export_wav_with_gain(timeline, path, 0.0)
}

pub fn export_wav_with_gain(timeline: Timeline, path: &Path, gain_db: f64) -> Result<ExportReport> {
    ensure!(gain_db.is_finite(), "Invalid export gain");
    let gain = db_gain(gain_db);
    ensure!(gain.is_finite(), "Export gain exceeds numeric range");
    let mut mixer = Mixer::open(timeline)?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stage = NamedTempFile::new_in(directory)?;
    let mut wav = RecordingWav::from_file(stage.reopen()?, mixer.rate, 2)?;
    mixer.preroll(|| false)?;
    let mut block = [[0.0; 2]; BLOCK];
    let mut peak = 0.0_f32;
    loop {
        let size = mixer.read(&mut block)?;
        if size == 0 {
            break;
        }
        for &frame in &block[..size] {
            let frame = frame.map(|v| (f64::from(v) * gain) as f32);
            ensure!(
                frame.iter().all(|v| v.is_finite()),
                "Export gain exceeds sample range"
            );
            peak = peak.max(frame[0].abs()).max(frame[1].abs());
            wav.write(frame)?;
        }
    }
    wav.finish()?;
    stage
        .persist_noclobber(path)
        .with_context(|| format!("Save a new WAV at {}", path.display()))?;
    Ok(ExportReport {
        frames: mixer.length(),
        sample_rate: mixer.rate,
        peak,
    })
}

struct Source {
    clip: RenderClip,
    reader: WavInput,
}

pub(crate) struct Mixer {
    lanes: Vec<Lane>,
    pub(crate) rate: u32,
    start: Frame,
    position: Frame,
    end: Frame,
}

struct Lane {
    sources: Vec<Source>,
    voices: Vec<Voice>,
    next_note: usize,
    active_notes: Vec<usize>,
    processors: Vec<Processor>,
    bus: Box<[[f64; 2]; BLOCK]>,
    output: Option<usize>,
    gain: f64,
    balance: [f64; 2],
    mute_gain: f64,
    audible: bool,
    gain_points: Vec<GainPoint>,
    tail: Frame,
    end: Frame,
}

impl Mixer {
    pub(crate) fn open(timeline: Timeline) -> Result<Self> {
        ensure!(
            timeline.start < timeline.end && timeline.end <= MAX_TIMELINE_FRAMES,
            "Invalid render range"
        );
        let mut lanes = Vec::with_capacity(timeline.tracks.len());
        let mut first_source = timeline.start;
        let mut has_state = false;
        for (index, track) in timeline.tracks.into_iter().enumerate() {
            ensure!(
                track.output.is_none_or(|out| out < index),
                "Invalid bus processing order"
            );
            let mut sources = Vec::with_capacity(track.clips.len());
            for clip in track.clips {
                let reader = WavInput::open(&clip.path)?;
                let info = reader.info();
                ensure!(
                    info.sample_rate == timeline.sample_rate
                        && info.frames == clip.source_frames
                        && info.channels == clip.channels,
                    "WAV metadata changed at {}",
                    clip.path.display()
                );
                ensure!(
                    clip.frames <= info.frames && clip.source_start <= info.frames - clip.frames,
                    "Invalid source range"
                );
                first_source = first_source.min(clip.start);
                sources.push(Source { clip, reader });
            }
            let mut processors = Vec::new();
            let mut tail = 0_u64;
            for insert in track.inserts.into_iter().filter(|insert| insert.enabled) {
                processors.push(Processor::new(insert.settings, timeline.sample_rate)?);
                tail = tail.saturating_add(insert.settings.tail(timeline.sample_rate));
            }
            has_state |= !processors.is_empty();
            let rate = timeline.sample_rate;
            let mut voices: Vec<_> = if let Some(drums) = track.drums {
                let mut kit: [Option<Arc<Drum>>; 128] = std::array::from_fn(|_| None);
                let mut used = [false; 128];
                for note in &track.notes {
                    used[usize::from(note.key)] = true;
                }
                for drum in drums {
                    let key = usize::from(drum.channel.key);
                    if used[key] && !drum.channel.muted {
                        kit[key] = Some(Arc::new(Drum::load(drum, rate)?));
                    }
                }
                track
                    .notes
                    .iter()
                    .filter_map(|&note| {
                        let sound = kit[usize::from(note.key)].as_ref()?.clone();
                        Some(Voice::sampled_drum(note, rate, sound))
                    })
                    .collect()
            } else {
                track
                    .notes
                    .into_iter()
                    .map(|note| Voice::new(note, track.kind, rate))
                    .collect()
            };
            voices.sort_unstable_by_key(Voice::start);
            if let Some(voice) = voices.first() {
                first_source = first_source.min(voice.start());
            }
            let pan = f64::from(track.pan);
            lanes.push(Lane {
                sources,
                voices,
                next_note: 0,
                active_notes: Vec::new(),
                processors,
                bus: Box::new([[0.0; 2]; BLOCK]),
                output: track.output,
                gain: db_gain(f64::from(track.gain_db)),
                balance: [1.0 - pan.max(0.0), 1.0 + pan.min(0.0)],
                mute_gain: 1.0,
                audible: true,
                gain_points: track.gain_points,
                tail,
                end: if track.kind == TrackKind::Bus {
                    0
                } else {
                    track.end
                },
            });
        }
        let mut end = timeline.end;
        for index in (0..lanes.len()).rev() {
            if lanes[index].end == 0 {
                continue;
            }
            let lane_end = lanes[index].end.saturating_add(lanes[index].tail);
            ensure!(
                lane_end <= MAX_TIMELINE_FRAMES,
                "Effects extend past the RIFF frame limit"
            );
            lanes[index].end = lane_end;
            if let Some(parent) = lanes[index].output {
                lanes[parent].end = lanes[parent].end.max(lane_end);
            } else {
                end = end.max(lane_end);
            }
        }
        Ok(Self {
            lanes,
            rate: timeline.sample_rate,
            start: timeline.start,
            position: if has_state {
                first_source
            } else {
                timeline.start
            },
            end,
        })
    }

    pub(crate) fn open_live(live: &openlab_project::LiveTimeline, at: Frame) -> Result<Self> {
        let mut timeline = live.timeline.clone();
        timeline.start = at.min(MAX_TIMELINE_FRAMES - 1);
        timeline.end = timeline.end.max(timeline.start + 1);
        let mut mixer = Self::open(timeline)?;
        // Interactive seeks and structural edits have bounded warm-up, even in long sessions.
        mixer.position = mixer
            .position
            .max(mixer.start.saturating_sub(Frame::from(mixer.rate) / 5));
        mixer.update_mix(live);
        for lane in &mut mixer.lanes {
            lane.mute_gain = f64::from(lane.audible);
        }
        Ok(mixer)
    }

    pub(crate) fn update_mix(&mut self, live: &openlab_project::LiveTimeline) {
        for ((lane, track), &audible) in self
            .lanes
            .iter_mut()
            .zip(&live.timeline.tracks)
            .zip(&live.audible)
        {
            lane.gain = db_gain(f64::from(track.gain_db));
            let pan = f64::from(track.pan);
            lane.balance = [1.0 - pan.max(0.0), 1.0 + pan.min(0.0)];
            lane.gain_points.clone_from(&track.gain_points);
            lane.audible = audible;
        }
    }

    pub(crate) fn length(&self) -> Frame {
        self.end - self.start
    }

    pub(crate) fn preroll(&mut self, stopped: impl Fn() -> bool) -> Result<()> {
        let mut discard = [[0.0; 2]; BLOCK];
        while self.position < self.start && !stopped() {
            let count = (self.start - self.position).min(BLOCK as Frame) as usize;
            self.read(&mut discard[..count])?;
        }
        Ok(())
    }

    pub(crate) fn read(&mut self, destination: &mut [[f32; 2]]) -> Result<usize> {
        let count = destination
            .len()
            .min(BLOCK)
            .min((self.end - self.position) as usize);
        let block_end = self.position + count as Frame;
        let mut mix = [[0.0_f64; 2]; BLOCK];
        let mut incoming = [[0.0_f32; 2]; BLOCK];
        for lane in &mut self.lanes {
            lane.bus[..count].fill([0.0; 2]);
        }
        let mute_step = 200. / f64::from(self.rate);
        for index in (0..self.lanes.len()).rev() {
            let (parents, current) = self.lanes.split_at_mut(index);
            let lane = &mut current[0];
            let frames = count.min(lane.end.saturating_sub(self.position) as usize);
            if frames == 0 {
                continue;
            }
            lane.read_sources(self.position, block_end, &mut incoming)?;
            lane.play_notes(self.position, block_end);
            let output = match lane.output {
                Some(parent) => &mut *parents[parent].bus,
                None => &mut mix,
            };
            for (offset, (out, dry)) in output[..frames]
                .iter_mut()
                .zip(&lane.bus[..frames])
                .enumerate()
            {
                let mut signal = *dry;
                for processor in &mut lane.processors {
                    signal = processor.process(signal);
                }
                let gain = if lane.gain_points.is_empty() {
                    lane.gain
                } else {
                    automation(&lane.gain_points, self.position + offset as Frame)
                };
                let target = f64::from(lane.audible);
                lane.mute_gain += (target - lane.mute_gain).clamp(-mute_step, mute_step);
                let gain = gain * lane.mute_gain;
                out[0] += signal[0] * gain * lane.balance[0];
                out[1] += signal[1] * gain * lane.balance[1];
            }
        }
        for (output, sum) in destination[..count].iter_mut().zip(mix) {
            let limit = f64::from(f32::MAX);
            *output = sum.map(|x| {
                if x.is_nan() {
                    0.0
                } else {
                    x.clamp(-limit, limit) as f32
                }
            });
        }
        self.position = block_end;
        Ok(count)
    }
}

impl Lane {
    fn read_sources(
        &mut self,
        position: Frame,
        block_end: Frame,
        incoming: &mut [[f32; 2]; BLOCK],
    ) -> Result<()> {
        for source in &mut self.sources {
            let clip = &source.clip;
            let start = clip.start.max(position);
            let end = (clip.start + clip.frames).min(block_end);
            if start >= end {
                continue;
            }
            let first = (start - position) as usize;
            let span = (end - start) as usize;
            source
                .reader
                .read_at(
                    clip.source_start + start - clip.start,
                    &mut incoming[..span],
                )
                .with_context(|| format!("Read media {}", clip.path.display()))?;
            for (i, (mixed, frame)) in self.bus[first..first + span]
                .iter_mut()
                .zip(&*incoming)
                .enumerate()
            {
                let offset = start - clip.start + i as Frame;
                let gain = fade_gain(offset, clip.frames, clip.fade_in, clip.fade_out);
                mixed[0] += f64::from(finite_sample(frame[0])) * gain;
                mixed[1] += f64::from(finite_sample(frame[1])) * gain;
            }
        }
        Ok(())
    }

    fn play_notes(&mut self, position: Frame, block_end: Frame) {
        self.active_notes
            .retain(|&index| self.voices[index].end() > position);
        while let Some(voice) = self
            .voices
            .get(self.next_note)
            .filter(|voice| voice.start() < block_end)
        {
            if voice.end() > position {
                self.active_notes.push(self.next_note);
            }
            self.next_note += 1;
        }
        for &index in &self.active_notes {
            let voice = &self.voices[index];
            let start = voice.start().max(position);
            let end = voice.end().min(block_end);
            for frame in start..end {
                let [left, right] = voice.sample(frame);
                let output = &mut self.bus[(frame - position) as usize];
                output[0] += left;
                output[1] += right;
            }
        }
    }
}

fn fade_gain(offset: Frame, length: Frame, fade_in: Frame, fade_out: Frame) -> f64 {
    let up = if offset < fade_in {
        offset as f64 / fade_in as f64
    } else {
        1.0
    };
    let tail = length - 1 - offset;
    let down = if tail < fade_out {
        tail as f64 / fade_out as f64
    } else {
        1.0
    };
    up * down
}

fn automation(points: &[GainPoint], frame: Frame) -> f64 {
    let right = points.partition_point(|point| point.frame <= frame);
    let db = if right == 0 {
        f64::from(points[0].db)
    } else if right == points.len() {
        f64::from(points[right - 1].db)
    } else {
        let a = points[right - 1];
        let b = points[right];
        let blend = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
        f64::from(a.db) + blend * (f64::from(b.db) - f64::from(a.db))
    };
    db_gain(db)
}
