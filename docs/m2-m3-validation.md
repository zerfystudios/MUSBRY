# M2 and M3 validation

## Repeatable checks

```powershell
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo build --locked --release --workspace
cargo deny --all-features check
powershell.exe -NoProfile -STA -File tests/smoke-studio.ps1 -Extended
```

The extended studio check records briefly from the default Windows microphone. It verifies the original native record/import/save/export/reopen sequence, freeze/unfreeze, undo/redo, note entry on a synth and drum track, a saved stock effect, and WAV export from the edited project.

Signal tests verify source offsets and clip fades, cyclic routing rejection, solo through nested buses, sample-based gain interpolation, freeze parity, precise delay taps and seek parity, EQ/filter responses at 44.1/48/96 kHz, compression and saturation, rendered synth pitch, audible drum events, MIDI tempo conversion and MIDI round trip.

On November 28, 2026, the Windows release build passed the extended studio check using the AT2020USB+ setup documented in [M0 validation](m0-validation.md). It saved and rendered four tracks covering two WAV tracks, one synth with a compressor, and a drum track with kick and snare. The two mixes before and after the instrument edits both measured 123,840 stereo frames at 48 kHz. The RMS difference between the mixes was 0.048596 full scale. All 22 automated tests passed with formatting, workspace checks, Clippy, release build and the Windows dependency audit.

The final release rerun passed the extended studio check and the WASAPI digital loopback. The loopback matched the fixture with a correlation of 1.00000 and a scheduled-render-to-capture timestamp offset of 21.283 ms.

## Third-party plugin processing diagnostic

```powershell
.\target\release\openlab-plugin-probe.exe render 'C:\plugins\Example.clap' 'dry.wav' 'wet-clap.wav'
.\target\release\openlab-plugin-probe.exe render 'C:\plugins\Example.vst3' 'dry.wav' 'wet-vst3.wav'
```

Select a trusted x64 module containing one stereo effect and use a new destination. The worker uses the effect's initial settings and negotiates one stereo input and output. The diagnostic renders up to 30 seconds of input in 512-frame blocks. Output has the same frame count as the input. Include silence at the end of the input for effects that ring out. Plugin delay compensation, sidechains, presets, instrument events and live project processing remain open.

The DPF-Plugins v1.7 x64 MVerb build processed a 57,600-frame stereo tone-and-silence fixture at 48 kHz as both CLAP and VST3. Each format changed the input by a mean absolute 0.02686428 full scale. The two output WAVs had identical SHA-256 hashes. A scan of the same archive passed 30 module lifecycle probes. The automated failure test confirms invalid plugin files leave no published WAV and existing output stays intact. [DPF-Plugins v1.7](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7)

## Current boundaries

- A take group switches its audible whole take. Keep the active take before splitting. Source files remain owned and alternate choices can be restored with undo in the current session. Region comping remains open.
- Gain automation interpolates in dB between points and holds the edge values outside them. Pan uses stereo balance. The current output graph has one destination per track. Sends, sidechain, plug-in parameters and automation recording remain open.
- Freeze prints from frame zero through the stock tails. It stores a stereo render before fader, pan, automation and bus routing. It supports audio, synth and drum source tracks. A frozen source must be unfrozen before editing its clips, notes or inserts.
- MIDI import converts tempo changes into absolute frame positions. SMF export writes notes and velocity against a fixed 120 BPM clock with tick quantization. The note editors use an independent 16-step grid with adjustable tempo, page and octave. Hardware MIDI, controllers, tempo-map editing, advanced articulation and the sampler remain open.
- The stock rack has six processors and eight built-in settings. The full stock catalog, factory content, real-time external hosting and the G3 matrix remain open.
