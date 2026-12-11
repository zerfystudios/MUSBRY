use anyhow::Result;
use openlab_dsp::{Insert, Processor};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::{Arc, Mutex};

type Processors = Vec<Processor>;

pub(crate) struct RackWorker {
    request: Arc<Mutex<Vec<Insert>>>,
    submitted: Vec<Insert>,
    pending: Producer<Processors>,
    retired: Consumer<Processors>,
    rate: u32,
}

pub(super) struct RackFeed {
    active: Processors,
    previous: Option<Processors>,
    pending: Consumer<Processors>,
    retired: Producer<Processors>,
    fade_frames: u32,
    remaining: u32,
}

pub(super) fn prepare(
    request: Arc<Mutex<Vec<Insert>>>,
    rate: u32,
) -> Result<(RackFeed, RackWorker)> {
    let submitted = request.lock().unwrap().clone();
    let active = build(&submitted, rate)?;
    let (pending, incoming) = RingBuffer::new(1);
    let (retiring, retired) = RingBuffer::new(1);
    Ok((
        RackFeed {
            active,
            previous: None,
            pending: incoming,
            retired: retiring,
            fade_frames: (rate / 200).max(1),
            remaining: 0,
        },
        RackWorker {
            request,
            submitted,
            pending,
            retired,
            rate,
        },
    ))
}

fn build(inserts: &[Insert], rate: u32) -> Result<Processors> {
    inserts
        .iter()
        .filter(|insert| insert.enabled)
        .map(|insert| Processor::new(insert.settings, rate))
        .collect()
}

impl RackWorker {
    pub fn refresh(&mut self) -> Result<()> {
        // Old delay and reverb buffers are released on the worker.
        let _ = self.retired.pop();
        if !self.pending.is_full() {
            let request = self.request.lock().unwrap();
            if *request != self.submitted {
                let changed = request.clone();
                drop(request);
                let rack = build(&changed, self.rate)?;
                if self.pending.push(rack).is_ok() {
                    self.submitted = changed;
                }
            }
        }
        Ok(())
    }
}

impl RackFeed {
    pub fn begin(&mut self) {
        if self.remaining > 0 || self.retired.is_full() {
            return;
        }
        if let Some(previous) = self.previous.take() {
            // A single producer owns this queue. Its consumer can only free a slot.
            let _ = self.retired.push(previous);
        }
        if let Ok(next) = self.pending.pop() {
            self.previous = Some(std::mem::replace(&mut self.active, next));
            self.remaining = self.fade_frames;
        }
    }

    pub fn active_count(&self) -> u32 {
        self.active.len() as u32
    }

    pub fn process(&mut self, sample: f32, gain: f32) -> [f32; 2] {
        if self.active.is_empty() && self.remaining == 0 {
            return [sample * gain; 2];
        }
        let dry = [f64::from(sample); 2];
        let mut frame = process(&mut self.active, dry);
        if self.remaining > 0 {
            let previous = process(self.previous.as_mut().unwrap(), dry);
            self.remaining -= 1;
            let mix = f64::from(self.remaining) / f64::from(self.fade_frames);
            for (sample, prior) in frame.iter_mut().zip(previous) {
                *sample += (prior - *sample) * mix;
            }
        }
        frame.map(|sample| (sample * f64::from(gain)) as f32)
    }
}

fn process(rack: &mut [Processor], mut frame: [f64; 2]) -> [f64; 2] {
    for effect in rack {
        frame = effect.process(frame);
    }
    frame
}
