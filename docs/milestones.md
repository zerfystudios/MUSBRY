# Development checklist

## M0 — Technical spikes

- [x] Read the full development specification and record scope, governance questions and requirement IDs.
- [x] Create the native Rust workspace, Cargo lock policy, architecture and ADRs.
- [x] Select and document candidate dependencies and licensing and provenance questions.
- [x] Implement a native audio-check window, short WAV capture and audition with Windows default endpoints.
- [x] Implement bounded RT-to-worker handoff, WAV checkpointing, and explicit no-data, stream and overflow failures.
- [x] Implement WASAPI render-endpoint loopback with correlation and timestamp estimates.
- [x] Implement a separate Windows x64 VST3 and CLAP scan/initialization probe.
- [x] Verify the native window, WASAPI loopback, real default capture, and replay with measured local evidence.
- [x] Verify plugin lifecycle against real VST3 and CLAP effects and instruments.
- [x] Measure startup, idle memory and observed callback sizes.
- [x] Run and record automated Windows checks.
- [ ] Validate an intentional music or speech recording and a cabled interface round-trip on reference hardware. Capture hardware, driver, sample rates, negotiated buffer sizes and listening notes. The local USB microphone smoke test is recorded in the validation report.
- [x] Select AGPL-3.0-or-later for MUSBRY's source code.
- [ ] Review MSRV, renderer, exclusive/ASIO distribution route, host isolation, and the proposed plugin exception before making release decisions.

## M1 — Internal recording studio

- [x] Add sample-frame session, track, clip and asset types.
- [x] Build the native studio with project creation, opening, recording, WAV import, basic arrangement, gain, mute and WAV mixdown.
- [x] Copy imported audio into the project, checkpoint recordings and stream WAV playback from disk.
- [x] Share block mixing between realtime and offline paths and verify sample-frame offsets in exported audio.
- [x] Add atomic manifest replacement, edit autosaves, single-writer protection and a way to adopt readable interrupted takes.
- [x] Verify the release build through the accessible studio controls and document the result.
- [x] Convert imported WAVs, playback and recording between supported project and device rates.
- [x] Select and remember independent WASAPI recording and playback devices. Route a chosen mono input to the dry take and Live OpenTune, or capture the first pair.
- [x] Configure independent Windows shared-mode input and output buffer periods and show the active periods during Live OpenTune.
- [ ] Independently audit conversion quality, measure physical round-trip latency with a low-buffer-capable interface, and calibrate simultaneous playback/capture on reference hardware.
- [x] Build regenerable background waveform overviews and migrate schema 1 and 2 projects to schema 3.
- [ ] Add multiresolution sample-detail waveforms, longer fault and recovery runs and the backup policy.
- [x] Open a two-hour 48 kHz WAV and verify a tail seek and frame-accurate export across save/reopen.
- [ ] Exercise sustained two-hour capture/playback, the 30-minute reference workload and G1/G2 hardware and failure gates.

## M2 — Editing and mixing

- [x] Add schema 2 migration and non-destructive split, playhead trim, duplicate, fades, and source retention.
- [x] Add durable edit transactions and session undo/redo.
- [x] Delete selected tracks from the keyboard and move clips between unfrozen audio tracks with undo and redo.
- [x] Copy and paste tracks within a project, reorder track headers, and paint frame-aligned clip repeats as undoable edits.
- [x] Copy and paste audio clips with keyboard shortcuts and context menus. Duplicate tracks from their headers.
- [x] Select multiple audio clips across tracks, move or paste them with their relative timing and lanes intact, and delete the selection with one-step undo.
- [x] Name and rename tracks from their headers with keyboard shortcuts and undo.
- [x] Add alternate takes, track mute/solo/pan, nested bus outputs, interpolated gain automation and pre-fader freeze/unfreeze.
- [x] Add frame-based notes, Standard MIDI File import and export, and rendered MIDI.
- [x] Estimate project BPM and key on first WAV import. Save both settings and use them in the transport, editing grids, MIDI export and OpenTune.
- [x] Display audio overviews at the clip source offset, add a dedicated track console, and meter real device input and output.
- [x] Seek and edit clips, MIDI, stock effects and mixer controls during playback. Play backing tracks during capture with per-take mute overrides.
- [ ] Add take-lane comping, region selection, crossfades, finer editing gestures, sends, sidechain, per-track meters and additional automation targets.
- [ ] Validate hardware MIDI, simultaneous recording/playback, device changes and full edit/export sessions with musicians.

## M3 — Stock instruments, effects and host

- [x] Add an editable stock rack with six tested processors, eight factory settings, reorder, bypass and project recall.
- [x] Add a polyphonic synth, procedural drum voices and a piano grid.
- [x] Add a 16-step drum rack with expandable stock and project-owned WAV channels, a sampler inspector, preview, and live and offline playback.
- [x] Add per-channel drum piano rolls with pitched notes, gated lengths, a velocity lane, selection, snapping and project undo.
- [x] Reveal additional sequencer bars when the rack is resized horizontally.
- [x] Validate isolated stereo WAV processing with real VST3 and CLAP effects and rerun all 30 module scans.
- [x] Import Windows x64 VST3/CLAP modules from the native browser and print compatible effects to a reversible clip render.
- [x] Add original stock chains and expose the rack from the track header and dock.
- [x] Show editable processor cards and provide the seven-stage Laroi and midwxst vocal racks with native dynamics, EQ, delay and room effects.
- [x] Give the arrangement a compact transport, pinned track column, a bar/time ruler and a workspace strip with a collapsible editor dock.
- [ ] Complete the stock catalog and preset library, melodic sampler, factory sounds, instrument modulation and full piano-roll/drum editing.
- [ ] Add timeline VST3/CLAP insert and instrument hosting, native editors, state, automation, latency compensation, routing, real-time isolation and the G3 validation matrix.

## M4 — Songwriting, customization and migration

- [x] Save timestamped sections with chords and lyrics, navigate with the transport, recover and undo edits, and export UTF-8 song sheets.
- [x] Ship nine selectable local palettes, including FruityLab, ProLab and Logistical, and reopen recent local projects.
- [x] Save and reload bounded, versioned stock rack presets with ordered processor identities, typed physical parameters and bypass.
- [x] Add offline OpenTune scale correction and OpenPitch note editing, formant compensation, and dry/processed switching to a saved clip.
- [x] Add OpenTune contour tracking with pitch-synchronous synthesis, independent retune speed, and a 100% Hard snap setting.
- [x] Add real-time OpenTune headphone monitoring, with pre-record audition, immediate correction changes, dry takes, live monitor level and optional backing playback.
- [x] Monitor the vocal track’s enabled stock effects after OpenTune, with a headphone-only rack bypass and independent stereo processing.
- [x] Denoise individual vocal clips locally and keep the original, pitch or plugin render, and timeline edits aligned.
- [x] Add parallel compression, de-esser range and split-band controls, gate hold and attenuation range, and reverb pre-delay to the stock vocal rack.
- [ ] Run a broader listening evaluation on sung vocals with overlapping instruments, environmental noise, and room reflections.
- [x] Estimate major or natural minor key from a monophonic vocal analysis and select it when the phrase gives enough evidence.
- [ ] Validate physical round-trip monitoring latency and expand live vocal routing. Complete OpenPitch timing and pitch contour editing, harmony, voice processing and cleanup, licensed library and search, migration wizard and authorized mappings, chord diagrams, theme import/export, layouts and shortcut customization.

## M5 — Mastering and creative tools

- [x] Measure integrated loudness, true peak and sample peak for the full mix and a separate local reference using bounded worker buffers. Support cancellation, matched playback and a headroom-limited gain export.
- [x] Supply an original four-track playable starter with editable MIDI, section markers and chord changes.
- [x] Extract a monophonic dry WAV clip into an editable synth track with source trim and timeline alignment.
- [ ] Complete OpenMix proposals, eight mastering chains with further parameter control, reference spectrum/dynamics views, mastering dither and delivery formats, polyphonic transcription, stem separation and model evaluation.

## M6 — Release engineering

- [x] Create an original native application icon, compile it into the Windows executable and provide 16–256 px ICO sizes.
- [x] Add an unsigned internal ZIP packaging workflow with binary checksums, locked dependency inventory and available upstream notices.
- [ ] Validate the clean-machine distribution, installer, signing, complete license and name clearance, full accessibility and third-party testing, musician beta, fault and performance matrices, and G6 release decision.

## Milestone backlog

| Milestone | Exit evidence to collect |
| --- | --- |
| M1 · Internal 0.1 | Capture/playback, sample clock, disk assets, basic timeline, project save/recovery and WAV mixdown. G1/G2. |
| M2 · Internal 0.2 | Editing and takes, buses and mixer, automation, freeze, MIDI framework, reversible edits and aligned export. |
| M3 · Internal 0.3–0.4 | Stock processors and presets, VST3/CLAP host and isolation, stock instruments, piano roll and drums. Real plugin test matrix. G3. |
| M4 · Internal 0.5–0.6 | OpenTune/OpenPitch, harmony, cleanup, migration, songwriting, themes and library. |
| M5 · Internal 0.7–0.9 | OpenMix, OpenMaster, references, audio-to-MIDI, stem separation, creative tools, model licensing, performance and accessibility. G4/G5. |
| M6 · 1.0 RC and public release | Beta musicians, fault testing, packaging and signing, notices and release documentation. Owner go/no-go. G6. |
