# Architecture

## Cargo boundaries

| Crate | Responsibility |
| --- | --- |
| `openlab-app` | Native project studio, timeline, file dialogs and the legacy audio-check mode. Owns user input and operation handles. |
| `openlab-engine` | WASAPI adapter, bounded capture and playback queues, shared block mixer, WAV export and diagnostic binary. |
| `openlab-project` | Versioned JSON manifest, autosave snapshots, portable disk assets, streamed WAV reads and checkpointed recording I/O. |
| `openlab-host` | Separate plugin probe supervisor and disposable worker processes. |
| `openlab-testkit` | Deterministic signals and measurements shared with the tests and diagnostic. |
| `openlab-core` | Session, track, clip, asset and sample-frame domain types. Tempo map and full command history remain pending. |
| `openlab-dsp` | Planned stock processors and signal analysis. |
| `openlab-midi` | Planned events, hardware and SMF. |
| `openlab-tools` | Planned cancellable offline jobs and optional model workers. |
| `openlab-library` | Planned presets, packs and migration transforms. |

The renderer uses eframe/egui with the measured OpenGL backend by default. A Direct3D 12 build is available for comparison. Rust handles the audio path through CPAL/WASAPI shared mode with Windows default input and output formats. The diagnostic CLI retains explicit loopback tests. The UI uses the specification's dark palette and an original provisional play/waveform mark. The production brand assets and name review remain release work.

## Audio ownership

```
Windows default input -> CPAL callback -> bounded SPSC queue -> writer worker -> Media WAV
Session snapshot + WAV readers -> block mixer -> bounded SPSC queue -> CPAL callback -> output
Session snapshot + WAV readers -> block mixer -> new stereo WAV
```

The callback converts or maps complete frames and updates atomic counters. It performs no project I/O, allocation, locks, logging, UI work or waits. The capture worker owns the stream and checkpoints the WAV header and buffered data roughly once a second. A failed capture, queue overflow or disk error returns a diagnostic and preserves the checkpointed file where possible. The worker joins the WASAPI stream before draining and finalizing remaining frames.

The bounded playback worker reads WAVs in 1,024-frame blocks and fills about 250 ms of read-ahead at typical device rates. The callback reports submitted frames for the playhead. Playback stops with a diagnostic if the queue goes empty before the end. The offline writer calls the same mixer and retains float headroom. A Windows output device clamps samples to its full-scale range. The session uses a `u64` sample position and a common sample rate. A validated converter and independently clocked overdubbing remain pending.

## Project persistence

See [ADR 0003](adr/0003-frame-timeline-and-recovery.md) for the schema, autosave, media ownership and native file workflow. The UI snapshots small manifest edits synchronously. Audio capture, import copying, file streaming and mixdown run on workers. The studio allows one active operation while an audio or file worker owns a project snapshot.

For a later processing graph, the control thread will validate routing and compile an ordered graph with preallocated buffers. Graph swaps occur at block boundaries, with retired graph ownership moving back to the control thread for destruction. MIDI and automation events carry in-block sample offsets. Plugin processing and analysis workers will have distinct lifecycle and scheduling budgets.

## Plugin boundary

The probe resolves standard x64 bundles or module files, validates the Windows PE architecture and starts a separate process per module. That process obtains the real format factory, enumerates classes/descriptors, initializes actual instances and tears them down. A timeout or worker crash is a failed probe. Native plugin code runs with the user's privileges. M3 owns audio processing, editor lifecycle, scan cache, fingerprinting, crash recovery and shared-memory IPC design.

See [ADR 0001](adr/0001-native-foundation.md), [ADR 0002](adr/0002-plugin-probe.md) and the [dependency evaluation](dependencies.md).
