# M0 validation

## Reproduce on Windows x64

```powershell
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace
cargo deny --all-features check
```

All commands passed locally. Cargo ran six tests covering exact WAV samples and channel order, header checkpointing and overwrite prevention, malformed/empty WAVs, mono/stereo mapping, float headroom, finite playback, known-offset chirp correlation, and rejection of malformed or x86 plugin binaries. The Windows GitHub Actions workflow is defined for future remote runs.

Run audio checks from a quiet Windows session with devices attached. Each recording command expects a new output path.

```powershell
New-Item -ItemType Directory -Force recordings
.\target\release\openlab-audio-check.exe devices
.\target\release\openlab-audio-check.exe record recordings\input-check.wav 1
.\target\release\openlab-audio-check.exe play recordings\input-check.wav
.\target\release\openlab-audio-check.exe loopback recordings\loopback-check.wav
```

`loopback` plays a short signal at a peak of 0.08 full scale, captures the default Windows render endpoint into a WAV and estimates alignment by normalized cross-correlation. That endpoint includes other desktop audio. `physical-loopback` uses the default input instead. For a cabled measurement, route a line output to a compatible line input with safe levels, align Windows mix rates, then repeat and retain the device, driver, signal, timestamps and results. The provided timestamp estimates compare WASAPI/QPC times and extrapolate from first frames. Report measured round-trip latency separately from callback block size.

The native smoke test drives the application's accessible Record, Stop and Play buttons. It records briefly from the default input and replays that new file.

```powershell
powershell.exe -NoProfile -File tests\smoke-native-window.ps1
powershell.exe -NoProfile -File tests\measure-startup.ps1
cargo build --locked --release -p openlab-app --no-default-features --features renderer-wgpu
powershell.exe -NoProfile -File tests\measure-startup.ps1
```

The plugin probe executes each explicitly selected module in a disposable process. Use plugins you trust. The metadata shown comes from the real factory and the reported success requires successful instance initialization and teardown.

```powershell
.\target\release\openlab-plugin-probe.exe probe 'C:\path\to\example.vst3'
.\target\release\openlab-plugin-probe.exe probe 'C:\path\to\example.clap'
.\target\release\openlab-plugin-probe.exe scan 'C:\path\to\trusted-plugins'
```

`scan` without a path uses Windows common and per-user VST3 and CLAP directories. The probe covers flat binaries, Windows x64 VST3 bundles, and CLAP directories containing a same-name module. Audio processing and hosted editors are M3 acceptance work.

## Local baseline on November 28, 2026

Windows 11 Pro x64 build 26200, AMD Ryzen 5 7600 (6 cores/12 threads), 31.1 GiB visible RAM, AMD Radeon RX 6700 XT and integrated Radeon graphics with driver 32.0.21045.29003. Audio endpoint was the AT2020USB+ microphone and headphone output. Rust 1.100.1, optimized release builds.

| Renderer | Launch to accessible Ready, ms | Idle working set, MiB | Peak working set, MiB | Idle private, MiB |
| --- | --- | --- | --- | --- |
| OpenGL, selected | 486.4 / 214.4 / 195.6 | 94.8 / 74.8 / 74.8 | 98.9 / 98.9 / 98.9 | 165.0 / 153.5 / 153.5 |
| Direct3D 12 | 878.6 / 293.4 / 296.6 | 210.0 / 184.9 / 185.0 | 210.0 / 184.9 / 185.0 | 493.7 / 478.3 / 478.2 |

Each trial opened a fresh process and measured the process after two seconds idle. Repeated trials can benefit from filesystem and driver caches. Working set and private bytes are Windows process counters. GPU allocations were outside this measurement. This is the development machine baseline. The spec's 8 GB reference machine, 4 GB machine, reference workload, and cold-cache measurements are pending.

| Audio check | Observed result |
| --- | --- |
| Default USB mic | 48,000 stereo frames captured at 48 kHz, peak 0.005953, 100 callbacks of 480 frames. |
| WASAPI render-endpoint capture | Two runs captured 38,400 stereo frames at 48 kHz, peak 0.079975, in 80 callbacks of 480 frames. Sweep correlation 1.00000 on both runs. Estimated scheduled-render-to-capture timestamp offsets were 21.264 and 21.275 ms. |
| Loopback WAV replay | All 38,400 frames submitted at 48 kHz, 83 callbacks, observed blocks of 480–1,056 frames. |
| Native Record → Stop → Play | The accessible controls saved and replayed each take on the AT2020USB+. The two stereo, 48 kHz takes lasted 0.82 and 0.81 seconds. |

Physical round-trip calibration, intentional music/speech quality checks, verified xrun counters, 128-frame operation, ASIO, WASAPI exclusive mode and the 30-minute mixed workload remain open. The current capture and audition path uses the default mix rates, supports the first two input channels, limits files to 30 seconds, and reports a sample-rate mismatch. Multitrack routing, resampling, aligned overdub, long-file streaming and full recovery are later milestones.

The external plugin run initialized and tore down all 30 modules in the [DPF-Plugins v1.7 Windows x64 archive](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7), including 3 Band EQ, Nekobi, and the ProM bundles. The probe covered 15 VST3 and 15 CLAP modules. The archive stays outside the source tree. Its observed SHA-256 is `fdc609e0936e9c999395b9ddd98a9a72739cb672d8838ab71849469aee50ad98`. Several CLAP modules reported the same factory ID. Preserve module identity alongside the factory ID in later state and cache designs.
