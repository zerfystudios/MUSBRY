use super::*;
use anyhow::ensure;
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use mix::{BLOCK, Mixer};
use monitor::{MonitorControl, MonitorFeed, MonitorReceive, MonitorSend, MonitorStatus};
use openlab_core::{Frame, MAX_TIMELINE_FRAMES};
use openlab_dsp::Insert;
use openlab_project::LiveTimeline;
use playback::{OutputSource, RateBuffer, open_output, write_frame};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{sync::Mutex, time::Instant};

#[derive(Default)]
struct Changes {
    seek: Option<Frame>,
    mix: Option<LiveTimeline>,
}

#[derive(Default)]
struct Control {
    changes: Mutex<Changes>,
    position: AtomicU64,
    generation: AtomicU64,
    end: AtomicBool,
    drain_ns: AtomicU64,
}

#[derive(Default)]
pub(super) struct RecordClock {
    pub input_ready: AtomicBool,
    pub playback_ns: AtomicU64,
}

pub struct LivePlayback {
    operation: Operation,
    control: Arc<Control>,
    record_clock: Option<Arc<RecordClock>>,
    monitor_send: Option<MonitorSend>,
    monitor_control: Option<Arc<MonitorControl>>,
    routing: AudioRouting,
}

impl AudioRouting {
    pub fn play_live(
        &self,
        path: PathBuf,
        mix: LiveTimeline,
        at: Frame,
        backing: bool,
    ) -> Result<LivePlayback> {
        LivePlayback::start_with_monitor(
            self,
            path,
            mix,
            at,
            backing.then(|| Arc::new(RecordClock::default())),
            None,
        )
    }

    pub fn record_live(
        &self,
        path: PathBuf,
        mix: LiveTimeline,
        at: Frame,
        tuning: TuneSettings,
        gain: f32,
        align_to_backing: bool,
    ) -> Result<LivePlayback> {
        self.record_with_rack(
            path,
            mix,
            at,
            MonitorSettings::new(tuning, gain),
            align_to_backing,
        )
    }

    pub fn record_with_rack(
        &self,
        path: PathBuf,
        mix: LiveTimeline,
        at: Frame,
        settings: MonitorSettings<'_>,
        align_to_backing: bool,
    ) -> Result<LivePlayback> {
        let tuning = settings.tuning;
        ensure!(
            (0.0..=1.0).contains(&tuning.amount)
                && (0.0..=160.0).contains(&tuning.retune_ms)
                && tuning.root < 12,
            "Invalid monitoring tuning"
        );
        let clock = RecordClock::default();
        if !align_to_backing {
            // A microphone-only take can start capturing while the output opens.
            clock.playback_ns.store(u64::MAX, Relaxed);
        }
        LivePlayback::start_with_monitor(self, path, mix, at, Some(Arc::new(clock)), Some(settings))
    }
}

impl LivePlayback {
    pub fn start(path: PathBuf, mix: LiveTimeline, at: Frame, backing: bool) -> Result<Self> {
        AudioRouting::default().play_live(path, mix, at, backing)
    }

    pub fn start_monitored(
        path: PathBuf,
        mix: LiveTimeline,
        at: Frame,
        tuning: TuneSettings,
        gain: f32,
        align_to_backing: bool,
    ) -> Result<Self> {
        AudioRouting::default().record_live(path, mix, at, tuning, gain, align_to_backing)
    }

    fn start_with_monitor(
        routing: &AudioRouting,
        path: PathBuf,
        mix: LiveTimeline,
        at: Frame,
        record_clock: Option<Arc<RecordClock>>,
        settings: Option<MonitorSettings<'_>>,
    ) -> Result<Self> {
        let (monitor_send, monitor) = settings.map(monitor::channel).unzip();
        let monitor_control = monitor_send.as_ref().map(|send| Arc::clone(&send.control));
        let control = Arc::new(Control::default());
        control.position.store(at, Relaxed);
        let clock = record_clock.clone();
        let output_control = Arc::clone(&control);
        let destination = LiveDestination {
            path,
            routing: routing.clone(),
        };
        let operation = Operation::start(move |stop, stats| {
            let result = run(
                destination,
                mix,
                &stop,
                stats,
                output_control,
                clock.as_ref(),
                monitor,
            );
            if let Some(clock) = clock {
                // An unavailable output must not prevent recording from the input.
                let _ = clock
                    .playback_ns
                    .compare_exchange(0, u64::MAX, Relaxed, Relaxed);
            }
            result
        })?;
        Ok(Self {
            routing: routing.clone(),
            operation,
            control,
            record_clock,
            monitor_send,
            monitor_control,
        })
    }

    pub fn seek(&self, at: Frame) {
        self.control.changes.lock().unwrap().seek = Some(at);
    }

    pub fn update(&self, mix: LiveTimeline) {
        self.control.changes.lock().unwrap().mix = Some(mix);
    }

    pub fn position(&self) -> Frame {
        self.control.position.load(Relaxed)
    }

    pub fn take_levels(&self) -> [f32; 2] {
        self.operation.take_levels()
    }

    pub fn is_finished(&self) -> bool {
        self.operation.is_finished()
    }

    pub fn stop(&self) {
        self.operation.stop();
    }

    pub fn wait(self) -> Result<Report> {
        self.operation.wait()
    }

    pub fn record(
        &mut self,
        path: PathBuf,
        options: CaptureOptions,
        rate: u32,
    ) -> Result<Operation> {
        ensure!(
            self.monitor_send.is_none() || matches!(options.input, Input::Default),
            "Live OpenTune requires a microphone input"
        );
        let clock = self
            .record_clock
            .clone()
            .context("Playback was not started for recording")?;
        let route = capture::Route {
            routing: self.routing.clone(),
            clock: Some(clock),
            monitor: self.monitor_send.take(),
        };
        Operation::start(move |stop, stats| {
            capture::record(path, options, Some(rate), stop, stats, route)
        })
    }

    pub fn monitor_status(&self) -> Option<MonitorStatus> {
        self.monitor_control
            .as_ref()
            .map(|monitor| monitor.status())
    }

    pub fn update_monitor(&self, tuning: TuneSettings, gain: f32) {
        if let Some(monitor) = &self.monitor_control {
            monitor.set_tuning(tuning);
            monitor.set_gain(gain);
        }
    }

    pub fn update_monitor_rack(&self, inserts: &[Insert]) {
        if let Some(monitor) = &self.monitor_control {
            monitor.set_rack(inserts);
        }
    }
}

struct LiveDestination {
    path: PathBuf,
    routing: AudioRouting,
}

fn run(
    LiveDestination { path, routing }: LiveDestination,
    mut mix: LiveTimeline,
    stop: &AtomicBool,
    stats: Arc<StreamStats>,
    control: Arc<Control>,
    clock: Option<&Arc<RecordClock>>,
    monitor: Option<MonitorReceive>,
) -> Result<Report> {
    let (device, spec) = routing.device(Input::OutputLoopback)?;
    let config = devices::stream_config(&spec, routing.output_buffer);
    let rate = mix.timeline.sample_rate;
    let device_rate = config.sample_rate;
    let mut at = control.position.load(Relaxed).min(MAX_TIMELINE_FRAMES - 1);
    let mut mixer = Mixer::open_live(&mix, at)?;
    mixer.preroll(|| stop.load(Relaxed))?;
    let (mut queue, consumer) = RingBuffer::new((device_rate as usize / 15).max(3 * BLOCK));
    let mut generation = 0;
    let mut block = [[0.; 2]; BLOCK];
    let mut audio = QueueWriter {
        queue: &mut queue,
        control: &control,
        block: &mut block,
        backing: clock.is_some(),
        buffer: RateBuffer::new(rate, device_rate)?,
        source_rate: u64::from(rate),
        device_rate: u64::from(device_rate),
        segment_start: at,
        emitted: 0,
        resume: false,
    };
    audio.refill(&mut mixer, &mut at, generation)?;
    if let Some(clock) = clock {
        let start = Instant::now();
        while !clock.input_ready.load(Relaxed) && !stop.load(Relaxed) {
            ensure!(start.elapsed() < STALL, "The recording input did not start");
            thread::sleep(WORKER_POLL);
        }
    }
    if stop.load(Relaxed) {
        return Ok(stats.report(name(&device), &config, path));
    }
    let monitor_control = monitor.as_ref().map(|receive| Arc::clone(&receive.control));
    let (monitor, mut rack_worker) = monitor
        .map(|pipe| pipe.at_rate(device_rate))
        .transpose()?
        .unzip();
    let stream = open_output(
        &device,
        config,
        spec.sample_format(),
        Feed {
            queue: consumer,
            control: Arc::clone(&control),
            stats: Arc::clone(&stats),
            // The capture worker shares this clock with the output callback.
            clock: clock.cloned(),
            monitor,
        },
    )?;
    if let Some(control) = monitor_control {
        control.set_output_period(&stream, device_rate);
    }
    stats.set_period(&stream);
    stream.play()?;
    let mut last_progress = Instant::now();
    let mut last_callback = 0;
    let mut drain_deadline = None;
    while !stop.load(Relaxed) && !stats.failed.load(Relaxed) {
        if let Some(worker) = &mut rack_worker {
            worker.refresh()?;
        }
        let Changes { seek, mix: updated } = std::mem::take(&mut *control.changes.lock().unwrap());
        let rebuild =
            seek.is_some() || updated.as_ref().is_some_and(|next| !same_graph(&mix, next));
        if let Some(next) = updated {
            ensure!(
                next.timeline.sample_rate == rate,
                "The project rate changed during playback"
            );
            mix = next;
            if !rebuild {
                mixer.update_mix(&mix);
            }
        }
        if rebuild {
            at = seek.unwrap_or(at).min(MAX_TIMELINE_FRAMES - 1);
            mixer = Mixer::open_live(&mix, at)?;
            mixer.preroll(|| stop.load(Relaxed))?;
            control.end.store(false, Relaxed);
            control.drain_ns.store(0, Relaxed);
            drain_deadline = None;
            if seek.is_some() {
                audio.reset(at);
                generation += 1;
                control.generation.store(generation, Relaxed);
            } else {
                audio.resume = true;
            }
        }
        audio.refill(&mut mixer, &mut at, generation)?;
        let callbacks = stats.callbacks.load(Relaxed);
        if callbacks != last_callback {
            last_callback = callbacks;
            last_progress = Instant::now();
        }
        ensure!(
            last_progress.elapsed() < STALL,
            "The audio output stopped requesting frames"
        );
        let remaining = control.drain_ns.load(Relaxed);
        if control.end.load(Relaxed) && remaining > 0 {
            let deadline = drain_deadline
                .get_or_insert_with(|| Instant::now() + Duration::from_nanos(remaining));
            if Instant::now() >= *deadline {
                break;
            }
        }
        thread::sleep(WORKER_POLL);
    }
    drop(stream);
    ensure!(
        !stats.failed.load(Relaxed),
        "The audio output stream failed"
    );
    Ok(stats.report(name(&device), &config, path))
}

fn same_graph(old: &LiveTimeline, new: &LiveTimeline) -> bool {
    let (old, new) = (&old.timeline, &new.timeline);
    old.end == new.end
        && old.sample_rate == new.sample_rate
        && old.tracks.len() == new.tracks.len()
        && old.tracks.iter().zip(&new.tracks).all(|(a, b)| {
            a.kind == b.kind
                && a.clips == b.clips
                && a.notes == b.notes
                && a.drums == b.drums
                && a.inserts == b.inserts
                && a.output == b.output
                && a.end == b.end
        })
}

struct Packet {
    samples: [f32; 2],
    next_frame: Frame,
    generation: u64,
}

struct QueueWriter<'a> {
    queue: &'a mut Producer<Packet>,
    control: &'a Control,
    block: &'a mut [[f32; 2]; BLOCK],
    backing: bool,
    buffer: RateBuffer,
    source_rate: u64,
    device_rate: u64,
    segment_start: Frame,
    emitted: u64,
    resume: bool,
}

impl QueueWriter<'_> {
    fn reset(&mut self, at: Frame) {
        self.buffer.reset();
        self.segment_start = at;
        self.emitted = 0;
        self.resume = false;
    }

    fn refill(&mut self, mixer: &mut Mixer, at: &mut Frame, generation: u64) -> Result<()> {
        while !self.control.end.load(Relaxed) && self.queue.slots() > 0 {
            if let Some(samples) = self.buffer.next() {
                self.emitted += 1;
                let next_frame = if self.buffer.finished() {
                    *at
                } else {
                    (self.segment_start + self.emitted * self.source_rate / self.device_rate)
                        .min(*at)
                };
                let _ = self.queue.push(Packet {
                    samples,
                    next_frame,
                    generation,
                });
                continue;
            }
            if self.buffer.finished() {
                if self.resume {
                    self.reset(*at);
                } else {
                    self.control.end.store(true, Relaxed);
                    break;
                }
            }
            let count = mixer.read(self.block)?;
            let render = if self.backing {
                let size = BLOCK.min((MAX_TIMELINE_FRAMES - *at) as usize);
                self.block[count..size].fill([0.; 2]);
                size
            } else {
                count
            };
            *at += render as Frame;
            self.buffer.submit(&self.block[..render], render < BLOCK)?;
        }
        Ok(())
    }
}

struct Feed {
    queue: Consumer<Packet>,
    control: Arc<Control>,
    stats: Arc<StreamStats>,
    clock: Option<Arc<RecordClock>>,
    monitor: Option<MonitorFeed>,
}

impl Feed {
    fn next_packet(&mut self, generation: u64) -> Option<Packet> {
        loop {
            if self.queue.peek().ok()?.generation > generation {
                return None;
            }
            let packet = self.queue.pop().ok()?;
            if packet.generation == generation {
                return Some(packet);
            }
        }
    }
}

impl OutputSource for Feed {
    fn stats(&self) -> &Arc<StreamStats> {
        &self.stats
    }

    fn render<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        channels: usize,
        rate: u64,
        info: &cpal::OutputCallbackInfo,
    ) {
        data.fill(T::from_sample_(0.));
        let n = data.len() / channels;
        if n == 0 {
            return;
        }
        let ts = info.timestamp();
        self.stats
            .observe_block(n, ts.playback.as_nanos(), ts.callback.as_nanos());
        let generation = self.control.generation.load(Relaxed);
        let mut levels = [0_f32; 2];
        let mut consumed = 0;
        let mut next_frame = None;
        let mut output_levels = [0.; 2];
        if let Some(monitor) = &mut self.monitor {
            monitor.begin(n);
        }
        for (index, output) in data.chunks_exact_mut(channels).enumerate() {
            let mut samples = [0.; 2];
            if let Some(packet) = self.next_packet(generation) {
                if let Some(clock) = &self.clock
                    && clock.playback_ns.load(Relaxed) == 0
                {
                    let time = ts.playback.as_nanos() as u64 + index as u64 * 1_000_000_000 / rate;
                    clock.playback_ns.store(time.max(1), Relaxed);
                }
                samples = packet.samples;
                next_frame = Some(packet.next_frame);
                consumed += 1;
            } else if self.monitor.is_none() {
                break;
            }
            if let Some(monitor) = &mut self.monitor {
                for (meter, sample) in levels.iter_mut().zip(samples) {
                    *meter = (*meter).max(sample.abs().min(1.));
                }
                let mic = monitor.next();
                write_frame(
                    output,
                    std::array::from_fn(|channel| samples[channel] + mic[channel]),
                    &mut output_levels,
                );
            } else {
                write_frame(output, samples, &mut levels);
            }
        }
        if let Some(monitor) = &self.monitor {
            monitor.finish();
        }
        if let Some(next_frame) = next_frame {
            self.control.position.store(next_frame, Relaxed);
            self.stats.frames.fetch_add(consumed, Relaxed);
        }
        self.stats.publish_levels(levels);
        for peak in if self.monitor.is_some() {
            output_levels
        } else {
            levels
        } {
            self.stats
                .peak_bits
                .fetch_max(u64::from(peak.to_bits()), Relaxed);
        }
        let end = self.control.end.load(Relaxed);
        // A missing output frame would put the backing out of step with the capture clock.
        if self.clock.is_some() && consumed < n as u64 && !end {
            self.stats.failed.store(true, Relaxed);
        }
        if end && self.queue.is_empty() {
            let lead = ts
                .playback
                .duration_since(ts.callback)
                .as_nanos()
                .min(STALL.as_nanos()) as u64;
            let drain = lead + n as u64 * 1_000_000_000 / rate;
            let _ = self
                .control
                .drain_ns
                .compare_exchange(0, drain, Relaxed, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlab_project::{Project, RecordingWav};
    use std::collections::HashSet;

    #[test]
    fn seek_drops_old_packets_without_consuming_the_next_generation() {
        let (mut queue, consumer) = RingBuffer::new(4);
        for (generation, next_frame) in [(0, 100), (1, 401), (2, 11)] {
            assert!(
                queue
                    .push(Packet {
                        samples: [0.; 2],
                        next_frame,
                        generation
                    })
                    .is_ok()
            );
        }
        let mut feed = Feed {
            queue: consumer,
            control: Arc::new(Control::default()),
            stats: Arc::new(StreamStats::default()),
            clock: None,
            monitor: None,
        };
        assert_eq!(feed.next_packet(1).unwrap().next_frame, 401);
        assert!(feed.next_packet(1).is_none());
        assert_eq!(feed.next_packet(2).unwrap().next_frame, 11);
    }

    #[test]
    fn recording_mute_changes_output_and_preserves_the_project() {
        let folder = tempfile::tempdir().unwrap();
        let mut project =
            Project::create(&folder.path().join("Live.openlab"), "Live".into(), 48_000).unwrap();
        let target = project.next_asset().unwrap();
        let mut wav = RecordingWav::create(&target.path, 48_000, 1).unwrap();
        for i in 0..5000 {
            wav.write([if i < 1000 { 0.25 } else { 0.5 }, 0.]).unwrap();
        }
        wav.finish().unwrap();
        project
            .attach(target.id, "Backing".into(), None, 0)
            .unwrap();
        let track = &project.session().tracks[0];
        let revision = project.session().revision;
        let normal = project.live_timeline(&HashSet::new()).unwrap();
        let muted = project.live_timeline(&HashSet::from([track.id])).unwrap();
        assert!(same_graph(&normal, &muted));
        let mut mixer = Mixer::open_live(&normal, 1000).unwrap();
        mixer.preroll(|| false).unwrap();
        let mut frames = [[0.; 2]; BLOCK];
        mixer.read(&mut frames).unwrap();
        assert_eq!(frames, [[0.5; 2]; BLOCK]);

        mixer.update_mix(&muted);
        mixer.read(&mut frames).unwrap();
        assert!(frames[0][0] > 0.49);
        assert_eq!(frames[300], [0.; 2]);
        mixer.update_mix(&normal);
        mixer.read(&mut frames).unwrap();
        assert_eq!(frames[300], [0.5; 2]);
        assert!(!project.session().tracks[0].muted);
        assert_eq!(project.session().revision, revision);
    }
}
