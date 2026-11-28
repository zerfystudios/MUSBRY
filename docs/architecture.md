# Architecture

## Cargo boundaries

| Crate | Responsibility |
| --- | --- |
| `openlab-app` | M0 native audio-check window. Owns user interaction and the operation handle. |
| `openlab-engine` | WASAPI adapter, capture queue, audition path and diagnostic binary. |
| `openlab-project` | Bounded WAV ingest and checkpointed recording I/O. Project manifest and recovery will live here. |
| `openlab-host` | Separate plugin probe supervisor and disposable worker processes. |
| `openlab-testkit` | Deterministic signals and measurements shared with the tests and diagnostic. |
| `openlab-core` | Planned domain model, frame transport, tempo map and edit commands. |
| `openlab-dsp` | Planned stock processors and signal analysis. |
| `openlab-midi` | Planned events, hardware and SMF. |
| `openlab-tools` | Planned cancellable offline jobs and optional model workers. |
| `openlab-library` | Planned presets, packs and migration transforms. |

The renderer uses eframe/egui with the measured OpenGL backend by default. A Direct3D 12 build is available for comparison. Rust handles the audio path through CPAL/WASAPI shared mode. M0 uses the Windows default endpoint mix formats and exposes an explicit loopback test through the diagnostic CLI. The UI uses the specification's dark palette and an original provisional play/waveform mark. The production brand assets and name review remain release work.

## Audio ownership

```
Windows default input -> CPAL callback -> bounded SPSC queue -> writer/control worker -> new WAV
WAV -> worker loads bounded audition buffer -> CPAL callback -> Windows default output
```

The callback converts or maps complete frames, updates atomic counters and publishes samples to the SPSC queue. It performs no project I/O, allocation, locks, logging, UI work or waits. A control/IO worker owns the stream handle, polls stop and failure flags, and checkpoints the WAV header and buffered data roughly once a second. A failed stream, queue overflow or disk error returns a diagnostic and identifies the file for inspection. Queue overflow stops capture at the first missing frame to avoid silently splicing time. The worker joins the WASAPI stream before draining and finalizing remaining frames. The audition path reads at most 30 seconds before starting playback and writes to the output callback's buffer directly.

For M1 and later, move transport and edit commands into the domain crate. The control thread validates routing, compiles an ordered graph with preallocated buffers and swaps graphs at block boundaries. Ownership of retired graphs moves back to the control thread for destruction. Disk workers use bounded read-ahead and capture queues. Realtime and offline rendering use the same compiled graph with independent state. MIDI and automation events carry in-block sample offsets. Latency/drift and device-loss handling remain gating work before calibrated overdubbing. Plugin processing and analysis workers will have distinct lifecycle and scheduling budgets.

## Plugin boundary

The probe resolves standard x64 bundles or module files, validates the Windows PE architecture and starts a separate process per module. That process obtains the real format factory, enumerates classes/descriptors, initializes actual instances and tears them down. A timeout or worker crash is a failed probe. Native plugin code runs with the user's privileges. M3 owns audio processing, editor lifecycle, scan cache, fingerprinting, crash recovery and shared-memory IPC design.

See [ADR 0001](adr/0001-native-foundation.md), [ADR 0002](adr/0002-plugin-probe.md) and the [dependency evaluation](dependencies.md).
