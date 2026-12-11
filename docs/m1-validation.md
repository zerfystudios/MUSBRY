# M1 studio validation

This increment covers the first local recording workflow and the initial R-01/R-02, E-01/E-02 and D-01 through D-04 slices.

## Automated Windows checks

```powershell
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace
cargo deny --all-features check
```

All checks passed locally with 11 passing test cases. Project tests verify single-writer locking, byte-for-byte owned audio, recovery without a primary overwrite, reopening a corrupt primary from autosave, sample-rate mismatch rejection, rejected malformed edits and adoption of checkpointed audio after an abrupt process exit. Mixer tests verify exact alignment across 1,024-frame blocks, silence in gaps, mono duplication, stereo overlap, mute, gain, float headroom, existing-file protection and a 31-second streamed render.

## Native workflow

The Audio settings regression exercised a named AT2020USB+ input and headphone output at 48 kHz. After a restart and a canceled input change, the studio recorded input channel 2 as a mono WAV of 110,843 frames at the project's 44.1 kHz rate. The backing fixture was imported at 32 kHz. A second run used the Steam Streaming Microphone and Speakers at 48 kHz and recorded 125,352 mono frames from channel 1. Both runs checked live correction changes before and during recording, temporary backing mute, and dry-take placement.

A separate right-channel chirp played on the explicitly selected Steam Streaming Speakers endpoint. WASAPI render loopback from channel 2 produced a mono WAV with normalized correlation 1.0000. Automated checks also cover absent endpoint IDs and out-of-range input channels. Physical round-trip latency and long-session drift remain open.

### Shared-mode buffer controls

The AT2020USB+ input and headphone output each advertised a single 480-frame period at 48 kHz. Automatic and Lowest available measured the same callback period. The Realtek and Steam Streaming pairs and the tested AMD HDMI output also reported 480 frames. Lowest available opened through the native shared engine API. A device that advertises sub-480-frame periods is still needed to validate smaller blocks on hardware. Physical round-trip timing also includes device conversion, queueing and the tuning DSP.

The native studio smoke test verified that both buffer choices survived a restart, Cancel discarded a draft change, and the 480-frame periods carried over from preview to recording. The mic produced a dry mono WAV at the project's 44.1 kHz rate while playing the resampled 32 kHz backing track.

```powershell
powershell.exe -NoProfile -STA -File tests/smoke-studio.ps1
powershell.exe -NoProfile -File tests/measure-startup.ps1 -Studio
```

The opt-in test uses the default Windows audio endpoints. It creates a project through the native dialog, records a short take, imports a managed copy onto a second track, plays, moves the imported clip to the playhead, saves, exports, closes and reopens the project, and plays again. The test records and exports on disk in the local OpenLab QA folder.

On November 28, 2026, the release build passed on the Windows 11 Pro x64 development system documented in [M0 validation](m0-validation.md). The AT2020USB+ take contained 61,920 stereo frames at 48 kHz. The imported file matched the take byte for byte. The exported WAV contained 123,840 frames with two bit-identical copies of the captured samples starting at frames 0 and 61,920. A separate WASAPI digital loopback after the streaming change kept a correlation of 1.00000 and a measured scheduled-render-to-capture timestamp offset of 21.294 ms.

Three fresh OpenGL studio launches reached the accessible Ready state in 226.4, 198.5 and 193.3 ms. Idle working set after two seconds was 75.2, 74.8 and 74.9 MiB. Private bytes were 159.7, 159.2 and 159.4 MiB. These are local process counters with warm system caches and separate GPU allocations.

## Open gates

- Projects use one rate and can convert supported WAVs and device streams. Conversion-quality review and calibrated overdub alignment remain open.
- Take-lane comping, region selection, crossfades and sample-detail waveforms remain on the [development checklist](milestones.md).
- Recovery has one edit snapshot and can adopt readable unattached recordings. A crash can lose samples after the last successful WAV checkpoint. Full version history, disk-full and unplug fault tests, and broader recovery validation are pending.
- Cabled interface loopback, low-buffer operation, ASIO, sustained two-hour recording and the 30-minute reference workload remain open. G1 and G2 stay open.
