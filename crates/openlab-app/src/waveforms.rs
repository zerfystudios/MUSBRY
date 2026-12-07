use eframe::egui;
use openlab_core::Uuid;
use openlab_project::{Project, WavePeaks};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

type Worker = JoinHandle<anyhow::Result<WavePeaks>>;
#[derive(Default)]
pub struct Waveforms {
    items: HashMap<Uuid, Result<WavePeaks, String>>,
    last_seen: HashMap<Uuid, u64>,
    running: Option<(Uuid, Worker)>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Waveforms {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Waveforms {
    pub fn get(
        &mut self,
        id: Uuid,
        project: &Project,
        ctx: &egui::Context,
    ) -> Option<&Result<WavePeaks, String>> {
        if self.running.as_ref().is_some_and(|(_, w)| w.is_finished()) {
            let (id, w) = self.running.take().unwrap();
            let result = w
                .join()
                .map_err(|_| "Waveform worker stopped".to_owned())
                .and_then(|r| r.map_err(|e| format!("{e:#}")));
            self.items.insert(id, result);
            self.last_seen.insert(id, ctx.cumulative_frame_nr());
        }
        let frame = ctx.cumulative_frame_nr();
        if self.items.contains_key(&id) {
            self.last_seen.insert(id, frame);
        }
        if self.running.is_none()
            && self.items.len() >= 128
            && !self.items.contains_key(&id)
            && let Some(victim) = self
                .last_seen
                .iter()
                .filter(|(_, seen)| seen.saturating_add(1) < frame)
                .min_by_key(|(_, seen)| *seen)
                .map(|(k, _)| *k)
        {
            self.items.remove(&victim);
            self.last_seen.remove(&victim);
        }
        if self.running.is_none()
            && self.items.len() < 128
            && !self.items.contains_key(&id)
            && let Some(source) = project.peak_source(id)
        {
            let cancel = self.cancel.clone();
            let ctx = ctx.clone();
            match std::thread::Builder::new()
                .name("openlab-waveform".into())
                .spawn(move || {
                    let result = source.load(|| cancel.load(Ordering::Relaxed));
                    ctx.request_repaint();
                    result
                }) {
                Ok(w) => self.running = Some((id, w)),
                Err(e) => {
                    self.items.insert(id, Err(e.to_string()));
                    self.last_seen.insert(id, frame);
                }
            }
        }
        if self.running.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        self.items.get(&id)
    }
}
