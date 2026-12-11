# Creative studio preview validation

Local Windows x64 release build, December 6, 2026. This report covers delivered parts of M1 through M6. [Milestone checklist](milestones.md)

![OpenLab arrangement with four editable instrument tracks](images/studio.png)

## What ran

| Check | Observed result |
| --- | --- |
| Locked Rust workspace | 31 default tests passed. The separately invoked large-file test also passed. Formatting, all-target/all-feature checking, strict Clippy, release build and cargo-deny passed. |
| Native creative workflow | Created Night Drive through the home screen. Four editable tracks, two timestamped sections and the original chord sheet survived save/reopen. The test played the song, observed actual output meter activity, edited lyrics, exported the song sheet, measured and auditioned the mix and a local reference, and exported a leveled WAV. |
| Presets, melody and themes | Added a compressor, saved the rack, removed it, reimported it and verified the serialized insert. A 440 Hz imported clip produced MIDI note 69 in a separate saved synth track. The recent-project button reopened that project. The Forest theme was selected and its local preference verified. QA used a private preferences folder. |
| Existing recording workflow | Captured about 1.27 seconds from the Windows default microphone. Imported, arranged and exported 2.54 seconds. Reopened the project, froze and restored a track, exercised undo/redo, edited synth and drums, and rendered the extended mix. |
| Two-hour asset | Created a 345,600,000-frame PCM16 mono WAV at 48 kHz. Reopened the saved project and sought directly to its last second. The stereo export contained exactly 48,000 frames and its final impulse measured 0.5 in both channels. Continuous two-hour recording and playback remain separate hardware tests. |
| Native packaging | The portable ZIP contains three Windows executables, checksums, project documentation and the Windows dependency inventory. Extraction, archive CRC, executable hashes and launch were checked on this development PC. The dependency inventory lists 171 packages, 151 with top-level notice files copied by the script. |
| Launch and memory | Three release launches exposed the native Ready label in 231.9, 196.0 and 196.8 ms. Working sets after two seconds were 88.4, 85.3 and 85.0 MiB. An additional first launch from an extracted folder measured 781.8 ms and 108.0 MiB. These are local observations under ordinary desktop load. |

## Audio verification

Night Drive runs for 8.06 seconds at 48 kHz, including instrument releases. OpenLab measured the raw stereo mix at **−18.4 LUFS**, **−5.1 dBTP** and **−5.3 dBFS sample peak**. Measuring the exported float WAV through the separate reference reader produced the same numbers. FFmpeg's independent EBU R128 filter measured −18.4 LUFS and −5.0 dBTP. Its measurement of the leveled WAV was **−14.6 LUFS and −1.1 dBTP** with a requested −14 LUFS target and −1 dBTP ceiling. The export used uniform gain, limited by the peak ceiling and a 0.2 dB reserve. Use the raw export for the unaltered mix.

Automated signals cover mono and stereo 1 kHz calibration, inter-sample overs, silence, clips shorter than the integrated window, cancellation, matched monitor gain, and rereading the peak-limited and loudness-limited exports. Pitch fixtures span 8, 44.1 and 48 kHz. They exercise harmonic notes in antiphase stereo, clip source offsets and timeline placement, silent gaps, noise rejection and cancellation. On the tested sustained notes, boundaries were within 32 ms of their source changes. Evaluation on real singing, vibrato, fast ornaments and noisy recordings is still needed.

## Scope and limitations

- Waveforms combine stereo extrema into a bounded overview. A peak can occupy an entire boundary bin at high zoom. Individual-sample editing, comp lanes, sends and sidechains remain open.
- The console edits a stopped graph. Its master and status meters read actual device samples. Per-track live meters and graph changes during playback remain open.
- Melody extraction operates on dry, single-note clips of up to five minutes in roughly the 70–1,050 Hz range. Rearticulated identical pitches without a sufficient gap may merge. Polyphonic separation, realtime pitch correction, formant editing and model-based stems remain open.
- Songbook sections store text chords and lyrics. Nine built-in palettes cover the workspace and common controls, including FruityLab, ProLab and Logistical. Guitar diagrams, imported theme schemas, full accessibility and the remaining library tools are pending.
- The native palette regression checks FruityLab, ProLab and Logistical in the Night Drive arrangement and mixer. It samples the rendered timeline, toolbar and region colors and verifies that OpenLab restores Logistical after reopening.
- Portable preset v1 supports bounded serial stock chains. The named processor type inside each physical parameter object identifies the stock node. External state, plugin nodes, alternate routing and mapping foreign formats remain open.
- The mastering page supports measurement, level matching and gain-only export. Peak estimators can differ across tools. Audition requires a matching stereo output rate. The eight mastering profiles, limiter, dither, spectral comparison and independent listening matrix remain open.
- Live third-party inserts, the full stock catalog, ASIO/exclusive mode, signed installer, full notice clearance, reference hardware and musician beta are pending. This archive is an unsigned internal preview.

## Reproduce

Run `cargo test --locked --workspace` and `cargo test --locked -p openlab-engine --test long_asset -- --ignored`. Build with `cargo build --release --locked --workspace`. Use the two opt-in Windows UI scripts and startup measurement described in the [test guide](../tests/README.md). Create a fresh portable archive with `scripts/package-preview.ps1`.
