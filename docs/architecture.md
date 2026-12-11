# Architecture

## Cargo boundaries

| Crate | Responsibility |
| --- | --- |
| `openlab-app` | Native project studio, timeline, file dialogs and the legacy audio-check mode. Owns user input and operation handles. |
| `openlab-engine` | WASAPI adapter, bounded capture and playback queues, shared block mixer, WAV export and diagnostic binary. |
| `openlab-project` | Versioned JSON manifest, autosave snapshots, portable disk assets, streamed WAV reads and checkpointed recording I/O. |
| `openlab-host` | Separate plugin probe supervisor and disposable worker processes. |
| `openlab-testkit` | Deterministic signals and measurements shared with the tests and diagnostic. |
| `openlab-core` | Session, editable source ranges, takes, bus validation, automation and frame-timed notes. |
| `openlab-dsp` | Stock FX configuration, numeric parameter validation and audio processor state. |
| `openlab-midi` | Standard MIDI File import with tempo conversion and note export. |
| `openlab-tools` | Planned cancellable offline jobs and optional model workers. |
| `openlab-library` | Planned presets, packs and migration transforms. |

The renderer uses eframe/egui with the measured OpenGL backend by default. A Direct3D 12 build is available for comparison. Rust handles the audio path through CPAL/WASAPI shared mode using each selected endpoint's native mix format. Audio settings store CPAL endpoint IDs and an optional mono input channel in local preferences. Each worker resolves its endpoint at stream open. A disconnected explicit device produces an error. The diagnostic CLI retains its Windows-default loopback tests. The UI uses the specification's dark palette and an original provisional play/waveform mark. The production brand assets and name review remain release work.

## Audio ownership

```
Selected input -> CPAL callback (mono channel or first pair) -> bounded SPSC queue -> writer worker -> Media WAV
Session snapshot + WAV readers -> block mixer -> bounded SPSC queue -> CPAL callback -> output
Session snapshot + WAV readers -> block mixer -> new stereo WAV
```

The callback converts or maps complete frames and updates atomic counters. It performs no project I/O, allocation, locks, logging, UI work or waits. The capture worker owns the stream and checkpoints the WAV header and buffered data roughly once a second. A failed capture, queue overflow or disk error returns a diagnostic and preserves the checkpointed file where possible. The worker joins the WASAPI stream before draining and finalizing remaining frames.

Playback workers read WAVs in 1,024-frame blocks. Diagnostic playback queues about 250 ms of audio and reports an underrun if the queue goes empty. The studio uses a shorter queue to keep seeking and mix edits responsive. Its callback reports submitted frames for the playhead. The offline writer calls the same mixer and retains float headroom. A Windows output device clamps samples to its full-scale range. The session uses a `u64` sample position and a common sample rate. Imports keep same-rate files byte-for-byte and convert other mono or stereo WAVs to project-rate float WAVs before publishing them to the project. The capture worker writes at the project rate, and both output paths convert to the native endpoint rate off the callback. The playhead continues to use project frames.

## Project persistence

See [ADR 0003](adr/0003-frame-timeline-and-recovery.md) for the schema, autosave, media ownership and native file workflow. The UI snapshots small manifest edits synchronously. Audio capture, import copying, file streaming and mixdown run on workers. The studio allows one active operation while an audio or file worker owns a project snapshot.

The mixer builds a validated acyclic track-to-bus graph for playback and export. It accumulates each lane in stereo, runs stock inserts in order, then applies gain automation, pan and audibility before adding to the parent bus or master. Offline exports warm stateful inserts from the first source and extend through their declared tails. MIDI notes are compiled into frame-ranged voices. Schema 2 introduced those fields with defaults for existing projects.

Studio playback updates the mix on the producer thread without reopening the audio device. Gain, pan, automation, mute and solo update existing lanes. Structural edits rebuild the mixer at its next queued frame. Seeks invalidate queued frames from the previous location. Both operations warm the new mixer for up to 200 ms and may briefly interrupt audio in dense sessions. The output callback reads only from the bounded queue.

The converter uses a Blackman-windowed sinc with bounded history, stereo frame processing, and rational frame positions. It filters frequencies beyond the destination bandwidth when downsampling. It supports sample rates from 8 to 192 kHz. [Windowed sinc interpolation](https://www.dsprelated.com/freebooks/pasp/Windowed_Sinc_Interpolation.html)

Recording with arrangement playback opens the input and output together. The capture callback drops samples before the first scheduled WASAPI output frame. Capture remains separate from the backing mix, and track mute overrides affect backing only until the take ends. Live OpenTune opens a file-free input/output preview when enabled before recording. Recording replaces the preview with the same return on the capture and backing streams. The input callback copies the selected mono channel or the first channel of the stereo pair into a bounded queue. The output callback rate-matches and processes that return, then adds it to the backing. The monitor path avoids the arrangement read-ahead queue. The output callback adopts tuning settings from atomic controls at the start of each block. The dry capture file remains independent. Device latency calibration and long-duration backing-to-capture clock compensation remain open.

The project retains bounded undo and redo history in memory, with each action committing a fresh autosave revision. A freeze renders a source track from frame zero with its inserts. The original clips, MIDI notes and effects stay in the project, while the frozen WAV receives live fader, pan, and bus processing.

The monitor uses the same stock processors as the timeline mixer. Its stream worker builds the selected rack at the native output rate. The callback takes the prepared rack at a block boundary and crossfades changes over five milliseconds. Bounded queues return retired processors to the worker for cleanup. OpenTune and the stereo rack run on the headphone return before its independent level control.

## Plugin boundary

The probe resolves standard x64 bundles or module files, validates the Windows PE architecture and starts a separate process per module. That process obtains the real format factory, enumerates classes/descriptors, initializes actual instances and tears them down. The offline diagnostic exercises stereo process callbacks with an explicit WAV and publishes the output only after a successful worker exit. Native plugin code runs with the user's privileges. Studio plugin inserts, editor lifecycle, scan cache, fingerprinting and real-time shared-memory IPC remain open.

Schema 3 adds a bounded, ordered collection of sample-frame song sections. Older projects upgrade in memory on open. Edits use the same revision, validation, recovery and undo path as arrangement changes. The project’s Peaks directory can be regenerated from owned media. A lazy background job decodes each visible asset into at most 8,192 min/max pairs, tags the cache with identity, length and modification time, and replaces the cache atomically. The UI caches up to 128 assets. This is an overview resolution.

Mix measurement streams the offline stereo graph, including effect tails, into a gated loudness/true-peak meter. File measurement streams the reference in its native channel layout. The matching calculation accounts for mono duplicated to stereo, caps gain at unity and leaves peak headroom for both auditions. Audio-device callbacks publish per-channel peak maxima through atomics, which the UI reads without locking the audio thread. Level export applies a constant gain to the float mix with a 0.2 dB reserve for inter-meter differences. The measured revision must match the open project.

Melody extraction runs on a cancellable worker. It decimates a bounded dry clip range, compares periodicity in overlapping 40 ms windows, chooses the more energetic channel and groups repeated pitch observations into frame-aligned MIDI notes. A successful result is one undoable addition to the session. The original take stays in the project.

See [ADR 0001](adr/0001-native-foundation.md), [ADR 0002](adr/0002-plugin-probe.md), [ADR 0004](adr/0004-track-graph-and-offline-plugin-boundary.md) and the [dependency evaluation](dependencies.md).
