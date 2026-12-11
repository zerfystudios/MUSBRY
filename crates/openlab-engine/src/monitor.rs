mod rack;

use crate::{
    AudioRouting, Input, Operation, Report, STALL, Scale, StreamStats, TuneSettings, WORKER_POLL,
    capture,
    devices::{CaptureChannels, stream_config},
    finite_sample, melody, name,
    playback::{OutputSource, open_output, write_frame},
};
use anyhow::{Result, ensure};
use cpal::{FromSample, SizedSample, traits::StreamTrait};
use openlab_dsp::Insert;
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{
    Arc, Mutex,
    atomic::{
        AtomicBool, AtomicU32,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};
use std::{path::PathBuf, thread, time::Instant};

const MIN_HZ: f64 = 70.;
const DELAY_MS: f64 = 9.5;

#[cfg(all(test, windows))]
#[test]
#[ignore = "uses a local input and output for a silent monitor probe"]
fn monitor_device_periods() -> Result<()> {
    use crate::AudioEndpoints;
    use anyhow::Context;
    use std::time::Duration;

    let devices = AudioEndpoints::scan()?;
    let id = |key, devices: &[crate::Endpoint]| -> Result<Option<String>> {
        let Ok(name) = std::env::var(key) else {
            return Ok(None);
        };
        let endpoint = devices
            .iter()
            .find(|d| d.name == name)
            .with_context(|| format!("Endpoint {name} is unavailable"))?;
        Ok(Some(endpoint.id.clone()))
    };
    let mut route = AudioRouting {
        input_id: id("OPENLAB_TEST_INPUT", &devices.inputs)?,
        output_id: id("OPENLAB_TEST_OUTPUT", &devices.outputs)?,
        ..Default::default()
    };
    let mut measured = Vec::new();
    for request in [None, Some(1)] {
        route.input_buffer = request;
        route.output_buffer = request;
        let monitor = route.monitor_input(
            TuneSettings {
                root: 0,
                scale: Scale::Chromatic,
                amount: 1.,
                retune_ms: 0.,
                preserve_formants: true,
            },
            0.,
        )?;
        let start = Instant::now();
        while !monitor.status().ready && !monitor.is_finished() && start.elapsed() < STALL {
            thread::sleep(WORKER_POLL);
        }
        thread::sleep(Duration::from_millis(300));
        let status = monitor.status();
        let input_block = monitor.control.input_block.load(Relaxed);
        monitor.operation.stop();
        let output = monitor.operation.wait()?;
        ensure!(
            status.ready && status.input_period > 0 && status.output_period > 0,
            "Native monitor did not start"
        );
        println!(
            "{request:?}: input period {} at {} Hz, observed {input_block} frames. Output period {} at {} Hz, observed {}–{} frames",
            status.input_period,
            status.input_rate,
            status.output_period,
            status.output_rate,
            output.min_block,
            output.max_block
        );
        measured.push((status, input_block, output.min_block));
    }
    let (auto, auto_input, auto_output) = measured[0];
    let (low, low_input, low_output) = measured[1];
    ensure!(
        low.input_period <= auto.input_period && low.output_period <= auto.output_period,
        "The lowest profile increased a device period"
    );
    if std::env::var_os("OPENLAB_TEST_REQUIRE_LOWER").is_some() {
        ensure!(
            low_input < auto_input || low_output < auto_output,
            "The tested endpoints did not deliver shorter callbacks"
        );
    }
    Ok(())
}

pub(super) struct MonitorControl {
    rack: Arc<Mutex<Vec<Insert>>>,
    active_inserts: AtomicU32,
    rate: AtomicU32,
    input_block: AtomicU32,
    input_period: AtomicU32,
    output_period: AtomicU32,
    output_rate: AtomicU32,
    gain: AtomicU32,
    key: AtomicU32,
    amount: AtomicU32,
    retune: AtomicU32,
    applied_amount: AtomicU32,
    ready: AtomicBool,
    overrun: AtomicBool,
}

impl MonitorControl {
    pub fn set_rack(&self, inserts: &[Insert]) {
        let mut current = self.rack.lock().unwrap();
        if current.as_slice() != inserts {
            current.clear();
            current.extend_from_slice(inserts);
        }
    }

    pub fn set_input_period(&self, stream: &cpal::Stream) {
        self.input_period
            .store(stream.buffer_size().unwrap_or(0), Relaxed);
    }

    pub fn set_output_period(&self, stream: &cpal::Stream, rate: u32) {
        self.output_period
            .store(stream.buffer_size().unwrap_or(0), Relaxed);
        self.output_rate.store(rate, Relaxed);
    }

    pub fn set_gain(&self, gain: f32) {
        self.gain
            .store(finite_sample(gain).clamp(0., 1.).to_bits(), Relaxed);
    }

    pub fn set_tuning(&self, tuning: TuneSettings) {
        let scale = match tuning.scale {
            Scale::Chromatic => 0,
            Scale::Major => 1,
            Scale::Minor => 2,
        };
        self.key
            .store((u32::from(tuning.root) % 12) | (scale << 8), Relaxed);
        self.amount.store(
            finite_sample(tuning.amount).clamp(0., 1.).to_bits(),
            Relaxed,
        );
        self.retune.store(
            finite_sample(tuning.retune_ms).clamp(0., 160.).to_bits(),
            Relaxed,
        );
    }

    fn tuning(&self) -> TuneSettings {
        let key = self.key.load(Relaxed);
        TuneSettings {
            root: key as u8,
            scale: match key >> 8 {
                1 => Scale::Major,
                2 => Scale::Minor,
                _ => Scale::Chromatic,
            },
            amount: f32::from_bits(self.amount.load(Relaxed)),
            retune_ms: f32::from_bits(self.retune.load(Relaxed)),
            preserve_formants: true,
        }
    }

    pub fn status(&self) -> MonitorStatus {
        MonitorStatus {
            ready: self.ready.load(Acquire),
            amount: f32::from_bits(self.applied_amount.load(Relaxed)),
            input_period: self.input_period.load(Relaxed),
            output_period: self.output_period.load(Relaxed),
            input_rate: self.rate.load(Relaxed),
            output_rate: self.output_rate.load(Relaxed),
            active_inserts: self.active_inserts.load(Relaxed),
        }
    }
}

#[derive(Clone, Copy)]
pub struct MonitorStatus {
    pub ready: bool,
    pub amount: f32,
    pub input_period: u32,
    pub output_period: u32,
    pub input_rate: u32,
    pub output_rate: u32,
    pub active_inserts: u32,
}

#[derive(Clone, Copy)]
pub struct MonitorSettings<'a> {
    pub tuning: TuneSettings,
    pub gain: f32,
    pub inserts: &'a [Insert],
}

impl MonitorSettings<'_> {
    pub fn new(tuning: TuneSettings, gain: f32) -> Self {
        Self {
            tuning,
            gain,
            inserts: &[],
        }
    }
}

/// A microphone return that can run before a take. It opens audio streams without a file writer.
pub struct InputMonitor {
    operation: Operation,
    control: Arc<MonitorControl>,
}

impl AudioRouting {
    pub fn monitor_input(&self, tuning: TuneSettings, gain: f32) -> Result<InputMonitor> {
        self.monitor_with_rack(MonitorSettings::new(tuning, gain))
    }

    pub fn monitor_with_rack(&self, settings: MonitorSettings<'_>) -> Result<InputMonitor> {
        let (send, receive) = channel(settings);
        let control = Arc::clone(&send.control);
        let routing = self.clone();
        let operation =
            Operation::start(move |stop, stats| preview(&routing, send, receive, &stop, stats))?;
        Ok(InputMonitor { operation, control })
    }
}

impl InputMonitor {
    pub fn start(tuning: TuneSettings, gain: f32) -> Result<Self> {
        AudioRouting::default().monitor_input(tuning, gain)
    }

    pub fn update(&self, tuning: TuneSettings, gain: f32) {
        self.control.set_tuning(tuning);
        self.control.set_gain(gain);
    }

    pub fn update_rack(&self, inserts: &[Insert]) {
        self.control.set_rack(inserts);
    }

    pub fn status(&self) -> MonitorStatus {
        self.control.status()
    }

    pub fn is_finished(&self) -> bool {
        self.operation.is_finished()
    }

    pub fn wait(self) -> Result<()> {
        self.operation.wait().map(|_| ())
    }
}

fn preview(
    routing: &AudioRouting,
    send: MonitorSend,
    receive: MonitorReceive,
    stop: &Arc<AtomicBool>,
    stats: Arc<StreamStats>,
) -> Result<Report> {
    let (input, input_spec) = routing.device(Input::Default)?;
    let channels = CaptureChannels::new(input_spec.channels(), routing.mono_channel)?;
    let (output, output_spec) = routing.device(Input::OutputLoopback)?;
    let input_stats = Arc::new(StreamStats::default());
    let input_stream = capture::open_monitor_input(
        &input,
        &input_spec,
        channels,
        routing.input_buffer,
        send,
        &input_stats,
        stop,
    )?;
    let control = Arc::clone(&receive.control);
    let config = stream_config(&output_spec, routing.output_buffer);
    let (monitor, mut rack_worker) = receive.at_rate(config.sample_rate)?;
    let output_stream = open_output(
        &output,
        config,
        output_spec.sample_format(),
        PreviewFeed {
            monitor,
            stats: Arc::clone(&stats),
        },
    )?;
    control.set_output_period(&output_stream, config.sample_rate);
    stats.set_period(&output_stream);
    if !stop.load(Relaxed) {
        input_stream.play()?;
        output_stream.play()?;
    }
    let mut last_activity = Instant::now();
    let mut last_frames = (0, 0);
    while !stop.load(Relaxed) {
        rack_worker.refresh()?;
        ensure!(
            !input_stats.failed.load(Relaxed),
            "Monitor input stream failed"
        );
        ensure!(!stats.failed.load(Relaxed), "Monitor output stream failed");
        let frames = (input_stats.frames.load(Relaxed), stats.frames.load(Relaxed));
        if frames.0 != last_frames.0 && frames.1 != last_frames.1 {
            last_frames = frames;
            last_activity = Instant::now();
        }
        ensure!(
            last_activity.elapsed() < STALL,
            "The microphone return stopped receiving audio"
        );
        thread::sleep(WORKER_POLL);
    }
    Ok(stats.report(name(&output), &config, PathBuf::new()))
}

struct PreviewFeed {
    monitor: MonitorFeed,
    stats: Arc<StreamStats>,
}

impl OutputSource for PreviewFeed {
    fn stats(&self) -> &Arc<StreamStats> {
        &self.stats
    }

    fn render<T: SizedSample + FromSample<f32>>(
        &mut self,
        data: &mut [T],
        channels: usize,
        _rate: u64,
        info: &cpal::OutputCallbackInfo,
    ) {
        data.fill(T::from_sample_(0.));
        let frames = data.len() / channels;
        let timestamp = info.timestamp();
        self.stats.observe_block(
            frames,
            timestamp.playback.as_nanos(),
            timestamp.callback.as_nanos(),
        );
        self.monitor.begin(frames);
        let mut levels = [0.; 2];
        for frame in data.chunks_exact_mut(channels) {
            write_frame(frame, self.monitor.next(), &mut levels);
        }
        self.monitor.finish();
        self.stats.frames.fetch_add(frames as u64, Relaxed);
        self.stats.publish_levels(levels);
    }
}

pub(super) struct MonitorSend {
    queue: Producer<f32>,
    pub control: Arc<MonitorControl>,
}

impl MonitorSend {
    pub fn begin(&self, rate: u32) {
        self.control.rate.store(rate, Relaxed);
    }

    pub fn block(&self, frames: usize) {
        self.control.input_block.store(frames as u32, Relaxed);
    }

    pub fn push(&mut self, sample: f32) {
        // Monitoring is best-effort. A full monitor queue must never interrupt a dry take.
        if self.queue.push(sample).is_err() {
            self.control.overrun.store(true, Release);
        }
    }
}

pub(super) struct MonitorReceive {
    queue: Consumer<f32>,
    pub control: Arc<MonitorControl>,
}

pub(super) fn channel(settings: MonitorSettings<'_>) -> (MonitorSend, MonitorReceive) {
    // Room for an unusually large hardware callback. The reader discards stale
    // samples instead of allowing this capacity to become monitoring latency.
    let (send, receive) = RingBuffer::new(16_384);
    let control = Arc::new(MonitorControl {
        rack: Arc::new(Mutex::new(settings.inserts.to_vec())),
        active_inserts: AtomicU32::new(0),
        rate: AtomicU32::new(0),
        input_block: AtomicU32::new(0),
        input_period: AtomicU32::new(0),
        output_period: AtomicU32::new(0),
        output_rate: AtomicU32::new(0),
        gain: AtomicU32::new(0),
        key: AtomicU32::new(0),
        amount: AtomicU32::new(0),
        retune: AtomicU32::new(0),
        applied_amount: AtomicU32::new(0),
        ready: AtomicBool::new(false),
        overrun: AtomicBool::new(false),
    });
    control.set_gain(settings.gain);
    control.set_tuning(settings.tuning);
    (
        MonitorSend {
            queue: send,
            control: Arc::clone(&control),
        },
        MonitorReceive {
            queue: receive,
            control,
        },
    )
}

impl MonitorReceive {
    pub fn at_rate(self, rate: u32) -> Result<(MonitorFeed, rack::RackWorker)> {
        let tune = LiveTune::new(rate, self.control.tuning());
        let (rack, worker) = rack::prepare(Arc::clone(&self.control.rack), rate)?;
        Ok((
            MonitorFeed {
                source: self,
                tune,
                rack,
                output_rate: f64::from(rate),
                step: 1.,
                phase: 1.,
                previous: 0.,
                current: 0.,
                gain: 0.,
                target_gain: 0.,
                primed: false,
                was_audible: false,
            },
            worker,
        ))
    }
}

pub(super) struct MonitorFeed {
    source: MonitorReceive,
    tune: LiveTune,
    rack: rack::RackFeed,
    output_rate: f64,
    step: f64,
    phase: f64,
    previous: f32,
    current: f32,
    gain: f32,
    target_gain: f32,
    primed: bool,
    was_audible: bool,
}

impl MonitorFeed {
    pub fn begin(&mut self, frames: usize) {
        self.rack.begin();
        let control = &self.source.control;
        self.target_gain = f32::from_bits(control.gain.load(Relaxed));
        self.tune.settings = control.tuning();
        let rate = f64::from(control.rate.load(Relaxed));
        if rate == 0. {
            return;
        }
        let nominal = rate / self.output_rate;
        let needed = (frames as f64 * nominal).round().max(1.) as usize;
        let batch = needed.max(control.input_block.load(Relaxed) as usize);
        let slack = (rate * 0.002) as usize;
        let target = batch + slack;
        let mut available = self.source.queue.slots();
        if control.overrun.swap(false, AcqRel) {
            if let Ok(chunk) = self.source.queue.read_chunk(available) {
                chunk.commit_all();
            }
            self.primed = false;
            self.reset_interpolation();
            return;
        }
        if available > target + batch {
            let drop = available - target;
            if let Ok(chunk) = self.source.queue.read_chunk(drop) {
                chunk.commit_all();
                available -= drop;
                self.reset_interpolation();
            }
        }
        // Correct small independent clock differences without growing the queue.
        let drift = ((available as f64 - target as f64) / rate * 0.25).clamp(-0.002, 0.002);
        self.step = nominal * (1. + drift);
        self.primed |= available >= needed;
    }

    pub fn next(&mut self) -> [f32; 2] {
        let mut mic = 0.;
        if self.primed {
            while self.phase >= 1. {
                match self.source.queue.pop() {
                    Ok(sample) => {
                        self.previous = self.current;
                        self.current = sample;
                        self.phase -= 1.;
                    }
                    Err(_) => {
                        self.primed = false;
                        self.reset_interpolation();
                        break;
                    }
                }
            }
            if self.primed {
                mic = self.previous + (self.current - self.previous) * self.phase as f32;
                self.phase += self.step;
            }
        }
        // Ramp the monitor level over a few milliseconds, including toggling it off.
        self.gain += (self.target_gain - self.gain) * self.tune.gain_rate;
        let tuned = if self.target_gain > 0. || self.gain >= 1e-5 {
            self.was_audible = true;
            self.tune.push(mic)
        } else {
            if self.was_audible {
                self.tune.clear();
                self.was_audible = false;
            }
            0.
        };
        self.rack.process(tuned, self.gain)
    }

    pub fn finish(&self) {
        self.source
            .control
            .active_inserts
            .store(self.rack.active_count(), Relaxed);
        if self.primed {
            self.source
                .control
                .applied_amount
                .store(self.tune.settings.amount.to_bits(), Relaxed);
            self.source.control.ready.store(true, Release);
        }
    }

    fn reset_interpolation(&mut self) {
        self.phase = 1.;
        self.previous = 0.;
        self.current = 0.;
    }
}

struct LiveTune {
    rate: f64,
    settings: TuneSettings,
    delay: f64,
    history: Vec<f32>,
    head: usize,
    stride: u32,
    analysis_clock: u32,
    smooth: [f32; 2],
    filter: f32,
    window: Vec<[f32; 2]>,
    hop: usize,
    pending: usize,
    curve: Vec<f64>,
    observation_rate: f64,
    period: f64,
    note: Option<f32>,
    correction: f32,
    shift: f64,
    delay_offset: f64,
    drift: f64,
    voiced: bool,
    wet: f32,
    gain_rate: f32,
}

impl LiveTune {
    fn new(rate: u32, settings: TuneSettings) -> Self {
        let stride = (rate / 8000).max(1);
        let rate = f64::from(rate);
        let observation_rate = rate / f64::from(stride);
        let hop = (observation_rate * 0.004).round() as usize;
        let delay = (rate * DELAY_MS / 1000.).ceil();
        Self {
            rate,
            settings,
            delay,
            history: vec![0.; (delay + rate / MIN_HZ).ceil() as usize + 3],
            head: 0,
            stride,
            analysis_clock: 0,
            smooth: [0.; 2],
            filter: (1. - (-std::f64::consts::TAU * 1800. / rate).exp()) as f32,
            window: vec![[0.; 2]; 7 * hop],
            hop,
            pending: 0,
            curve: vec![0.; (observation_rate / MIN_HZ).ceil() as usize + 2],
            observation_rate,
            period: rate / 220.,
            note: None,
            correction: 0.,
            shift: 0.,
            delay_offset: 0.,
            drift: 0.,
            voiced: false,
            wet: 0.,
            gain_rate: (1. - (-1000. / (3. * rate)).exp()) as f32,
        }
    }

    fn clear(&mut self) {
        self.history.fill(0.);
        self.window.fill([0.; 2]);
        self.smooth = [0.; 2];
        self.note = None;
        self.voiced = false;
        self.correction = 0.;
        self.shift = 0.;
        self.drift = 0.;
        self.delay_offset = 0.;
        self.wet = 0.;
    }

    fn push(&mut self, sample: f32) -> f32 {
        let sample = finite_sample(sample).clamp(-1., 1.);
        self.history[self.head] = sample;
        self.smooth[0] += self.filter * (sample - self.smooth[0]);
        self.smooth[1] += self.filter * (self.smooth[0] - self.smooth[1]);
        if self.analysis_clock == 0 {
            let start = self.window.len() - self.hop;
            self.window[start + self.pending] = [self.smooth[1], 0.];
            self.pending += 1;
            if self.pending == self.hop {
                self.update_pitch();
                self.window.rotate_left(self.hop);
                self.pending = 0;
            }
        }
        self.analysis_clock = (self.analysis_clock + 1) % self.stride;
        let dry = self.read(self.delay);
        self.wet += (f32::from(self.voiced) - self.wet) * self.gain_rate;
        let sample = if self.wet > 1e-4 {
            self.drift += (self.shift - self.drift) * f64::from(self.gain_rate);
            let wet = self.tuned_sample();
            dry + (wet - dry) * self.wet
        } else {
            self.drift = 0.;
            self.shift = 0.;
            self.delay_offset = 0.;
            dry
        };
        self.head = (self.head + 1) % self.history.len();
        sample
    }

    fn update_pitch(&mut self) {
        let Some((midi, _)) = melody::detect(&self.window, self.observation_rate, &mut self.curve)
        else {
            self.voiced = false;
            self.note = None;
            return;
        };
        let tuning = self.settings;
        let nearest = tuning.scale.target(tuning.root, midi);
        let target = self
            .note
            .filter(|old| (midi - old).abs() <= (midi - nearest).abs() + 0.12)
            .unwrap_or(nearest);
        let shift = (target - midi) * tuning.amount;
        let ease = if tuning.retune_ms <= 0. || self.note.is_none() {
            1.
        } else {
            1. - (-(1000. * self.hop as f32 / self.observation_rate as f32) / tuning.retune_ms)
                .exp()
        };
        self.correction += ease * (shift - self.correction);
        self.note = Some(target);
        let new_period = self.rate / (440. * 2_f64.powf((f64::from(midi) - 69.) / 12.));
        self.period += 0.5 * (new_period - self.period);
        self.shift = 1. - 2_f64.powf(f64::from(self.correction) / 12.);
        self.voiced = tuning.amount > 0.;
    }

    fn tuned_sample(&mut self) -> f32 {
        // Delay moves at the correction rate. When it wraps by one voice
        // cycle, both read heads share the same mix at the wrap boundary.
        // The heads use waveform samples from the past, including when pitching up.
        let position = self.delay_position();
        let a = self.read(self.delay + position);
        let phase = position.abs() / self.period;
        if phase <= 0.36 {
            return a;
        }
        let b = self.read(self.delay + position - position.signum() * self.period);
        let t = ((phase - 0.36) / 0.14) as f32;
        let mix = 0.5 * t * t * (3. - 2. * t);
        a + (b - a) * mix
    }

    fn delay_position(&mut self) -> f64 {
        let half = self.period * 0.5;
        self.delay_offset += self.drift;
        if !(-half..half).contains(&self.delay_offset) {
            self.delay_offset = (self.delay_offset + half).rem_euclid(self.period) - half;
        }
        self.delay_offset
    }

    fn read(&self, delay: f64) -> f32 {
        let at = (self.head as f64 - delay).rem_euclid(self.history.len() as f64);
        let i = at as usize % self.history.len();
        let a = self.history[i];
        let b = self.history[(i + 1) % self.history.len()];
        a + (b - a) * (at - at.floor()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn settings(root: u8, scale: Scale) -> TuneSettings {
        TuneSettings {
            root,
            scale,
            amount: 1.,
            retune_ms: 0.,
            preserve_formants: true,
        }
    }

    fn measure(samples: &[f32], rate: u32) -> f64 {
        let edges: Vec<_> = samples
            .windows(2)
            .enumerate()
            .filter_map(|(i, pair)| {
                let (a, b) = (f64::from(pair[0]), f64::from(pair[1]));
                (a <= 0. && b > 0.).then(|| i as f64 - a / (b - a))
            })
            .collect();
        f64::from(rate) * (edges.len() - 1) as f64 / (edges.last().unwrap() - edges[0])
    }

    #[test]
    fn live_pitch_snaps_in_both_directions_across_callback_boundaries() {
        let rate = 48_000;
        let mut tune = LiveTune::new(rate, settings(9, Scale::Minor));
        let mut phase = 0.;
        let samples: Vec<_> = (0..rate)
            .map(|i| {
                let hz = if i < rate / 2 { 106. } else { 448. };
                phase += TAU * hz / f64::from(rate);
                let raw = (0.30 * phase.sin()
                    + 0.09 * (2. * phase).sin()
                    + 0.035 * (3. * phase).sin()) as f32;
                tune.push(raw)
            })
            .collect();
        let low = measure(&samples[7_200..22_080], rate);
        let high = measure(&samples[31_200..47_800], rate);
        println!("Live hard correction: 106 to {low:.2} Hz, 448 to {high:.2} Hz");
        assert!((low - 110.).abs() < 0.9 && (high - 440.).abs() < 1.6);
        assert!(
            samples
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() < 0.6)
        );
    }

    #[test]
    fn live_dry_delay_is_nine_and_a_half_milliseconds_with_no_lookahead_queue() {
        for rate in [8_000, 44_100, 48_000, 192_000] {
            let mut tune = LiveTune::new(rate, settings(0, Scale::Chromatic));
            let delay = (f64::from(rate) * DELAY_MS / 1000.).ceil() as usize;
            let mut impulse = vec![0.; delay * 2];
            impulse[0] = 0.5;
            let result: Vec<_> = impulse
                .into_iter()
                .map(|sample| tune.push(sample))
                .collect();
            assert_eq!(result[delay], 0.5);
            assert!(result[..delay].iter().all(|&s| s == 0.));
        }
    }

    #[test]
    fn active_monitor_uses_the_new_correction_amount_without_restarting() {
        let settings = settings(9, Scale::Minor);
        let (mut send, receive) = channel(MonitorSettings::new(settings, 0.5));
        let rate = 48_000;
        send.begin(rate);
        send.block(480);
        let (mut feed, _rack_worker) = receive.at_rate(rate).unwrap();
        let mut frame = 0;
        for amount in [0., 0.5, 1., 0.25] {
            send.control.set_tuning(TuneSettings { amount, ..settings });
            let mut rendered = Vec::new();
            for _ in 0..55 {
                for _ in 0..480 {
                    let t = f64::from(frame) / f64::from(rate);
                    send.push((0.32 * (TAU * 429. * t).sin()) as f32);
                    frame += 1;
                }
                feed.begin(480);
                rendered.extend((0..480).map(|_| feed.next()[0]));
                feed.finish();
            }
            let expected = 429. * (440_f64 / 429.).powf(f64::from(amount));
            let actual = measure(&rendered[9600..], rate);
            let status = send.control.status();
            assert!(status.ready && status.amount == amount);
            assert!(
                (actual - expected).abs() < 0.9,
                "{amount}: {actual:.2} Hz, expected {expected:.2}"
            );
        }
    }

    #[test]
    fn live_track_rack_filters_and_spreads_the_microphone_and_can_be_bypassed() {
        use openlab_dsp::{Effect, VocalFx};

        let rate = 48_000;
        let (mut send, receive) = channel(MonitorSettings::new(
            TuneSettings {
                amount: 0.,
                ..settings(0, Scale::Chromatic)
            },
            0.5,
        ));
        send.begin(rate);
        send.block(480);
        let (mut feed, mut worker) = receive.at_rate(rate).unwrap();
        let mut frame = 0_u32;
        let mut measure = |inserts: &[Insert]| {
            send.control.set_rack(inserts);
            worker.refresh().unwrap();
            let mut energy = 0.;
            let mut stereo = 0.;
            for block in 0..50 {
                for _ in 0..480 {
                    let t = f64::from(frame) / f64::from(rate);
                    let sample = (0.5 * (TAU * 520. * t).sin()) as f32;
                    send.push(sample);
                    frame += 1;
                }
                feed.begin(480);
                for _ in 0..480 {
                    let [left, right] = feed.next();
                    if block >= 20 {
                        energy += f64::from(left).powi(2);
                        stereo += f64::from(left - right).powi(2);
                    }
                }
                feed.finish();
            }
            (energy, stereo, send.control.status().active_inserts)
        };
        let (dry, spread, active) = measure(&[]);
        assert!(dry > 100. && spread == 0. && active == 0);
        let filter = Effect::LowPass { hz: 240., q: 0.707 };
        let room = Effect::Vocal {
            processor: VocalFx::Room {
                mix: 0.5,
                size: 0.5,
                tone: 0.5,
                pre_delay_ms: 0.,
            },
        };
        let (wet, spread, active) = measure(&[
            Insert {
                enabled: true,
                settings: filter,
            },
            Insert {
                enabled: true,
                settings: room,
            },
        ]);
        assert!(wet < dry * 0.25 && spread > 0.001 && active == 2);
        let (bypassed, spread, active) = measure(&[
            Insert {
                enabled: false,
                settings: filter,
            },
            Insert {
                enabled: false,
                settings: room,
            },
        ]);
        assert!((bypassed / dry - 1.).abs() < 0.02 && spread == 0. && active == 0);
    }

    #[test]
    fn monitor_feeds_mismatched_device_rates_and_recovers_from_a_stale_queue() {
        let (mut send, receive) = channel(MonitorSettings::new(settings(0, Scale::Chromatic), 0.5));
        send.begin(44_100);
        send.block(441);
        let (mut feed, _rack_worker) = receive.at_rate(48_000).unwrap();
        let mut rendered = Vec::new();
        for block in 0..70 {
            for i in 0..441 {
                let t = f64::from(block * 441 + i) / 44_100.;
                send.push((0.32 * (TAU * 429. * t).sin()) as f32);
            }
            feed.begin(480);
            rendered.extend((0..480).map(|_| feed.next()[0]));
            feed.finish();
        }
        let hz = measure(&rendered[9_000..30_000], 48_000);
        println!("44.1-to-48 kHz monitor: 429 to {hz:.2} Hz");
        assert!(send.control.status().ready);
        assert!((hz - 440.).abs() < 1.6);
        assert!(rendered[9_000..].iter().any(|sample| sample.abs() > 0.12));

        for _ in 0..20_000 {
            send.push(0.85);
        }
        send.control.set_gain(0.);
        feed.begin(480);
        assert!(!feed.primed);
        for _ in 0..8_000 {
            let _ = feed.next();
        }
        assert!(feed.next()[0].abs() < 1e-5);
        for _ in 0..441 {
            send.push(0.);
        }
        feed.begin(480);
        assert!(feed.primed);
    }
}
