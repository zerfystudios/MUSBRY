# Milestone 0 dependency evaluation

| Candidate | M0 decision | License and follow-up |
| --- | --- | --- |
| Rust/MSVC, Cargo | Pin Rust 1.100.1 and Cargo.lock. Windows x64 is the current target. | [Rust toolchain documentation](https://rust-lang.org/install/). Declare a workspace floor of 1.100 and re-evaluate it as the dependency graph settles. |
| eframe/egui 0.33.3, Glow 0.16.0, wgpu 27.0.1 | Default to Glow/OpenGL based on the startup and memory comparison. Retain optional Direct3D 12. Enable AccessKit for both. Measure scaling, workload rendering and lower-end GPU behavior before the final renderer decision. | eframe, Glow and wgpu MIT OR Apache-2.0. eframe's provisional font package has extra OFL, Ubuntu Font License and attribution obligations. [eframe](https://github.com/emilk/egui), [wgpu](https://github.com/gfx-rs/wgpu). |
| CPAL 0.18.1 | Use WASAPI shared and expose real endpoint loopback. Investigate direct WASAPI if buffer, timestamp or device reconfiguration control is insufficient. | Apache-2.0. CPAL's ASIO build can obtain its SDK automatically. Pin and review the SDK before enabling it. Steinberg's published ASIO SDK offers GPLv3 or proprietary terms. [CPAL](https://github.com/RustAudio/cpal), [ASIO SDK license](https://github.com/audiosdk/asio/blob/main/LICENSE.txt). |
| rtrb 0.4.1, Hound 3.5.1, anyhow 1.0.105 | Adopt bounded SPSC frames, WAV checkpoints and off-callback error context. | rtrb/anyhow MIT OR Apache-2.0. Hound Apache-2.0. [rtrb](https://github.com/mgeier/rtrb), [Hound](https://github.com/ruuda/hound), [anyhow](https://github.com/dtolnay/anyhow). |
| Clack Host 0.2.0, libloading 0.8.9 | Use Clack for entry, descriptors and instantiation, with libloading flags set in the worker. | MIT OR Apache-2.0 for both bindings and loader. Review extensions and bundled portions before release. [CLAP specification](https://github.com/free-audio/clap), [Clack](https://github.com/prokopyl/clack), [libloading](https://github.com/nagisa/rust_libloading). |
| vst3 0.3.0 and Steinberg VST 3.8 SDK | Use Rust bindings for M0. No C++ SDK build or vendoring. | The published crate declares MIT OR Apache-2.0. Steinberg's current 3.8 SDK is MIT. Check binding generation provenance, SDK version, notices, and commercial plugin interoperability before distribution. [Coupler bindings](https://github.com/coupler-rs/vst3-rs), [SDK](https://github.com/steinbergmedia/vst3sdk). |
| Transit, Nexus | Review as engineering references. Transit supplies a comparison for native DAW baselines. Nexus provides host architecture examples, with a macOS-only GUI at review time. Retain an independent workspace. | Transit publishes MIT/Apache texts. Nexus declares MIT. Inspect the specific version and vendored components before reuse. [Transit](https://github.com/transit-audio/transit), [Nexus](https://github.com/simply-audio/nexus). |
| Symphonia, rubato, rustfft, serde, tracing, midir/midly | Evaluate decoding, rate conversion, transforms, schemas, off-RT logging and MIDI when those paths are introduced. | Audit pinned versions and optional codec/backend features before adoption. |
| Rubber Band or alternative, Basic Pitch, RNNoise, DeepFilterNet, Demucs candidates, ONNX Runtime | Evaluate stretch quality, transcription, noise and separation on licensed reference audio, with measured CPU/GPU and memory requirements. | Pin and review code, native runtime, model weights and assets independently. Rubber Band redistribution, Demucs weights, seven-stem quality and model consent remain unresolved. |

OpenLab's proposed core license is AGPL-3.0-or-later. Final selection and any commercial plugin exception require owner/legal review before repository publication. The public release also needs a dependency notice report/SBOM, font and asset attribution, trademark clearance, contribution and security policies, and reproducible signed packaging. The M0 source tree is local.

`deny.toml` checks RustSec advisories and an allowlist of upstream dependency licenses for Windows x64. This gate covers the locked Cargo graph. Release review also covers bundled content, provenance, and third-party obligations. The initial audit caught RustSec advisory [RUSTSEC-2026-0190](https://rustsec.org/advisories/RUSTSEC-2026-0190.html) on anyhow 1.0.102. The workspace upgraded to 1.0.105.

## M1 additions

OpenLab pins a local copy of CPAL 0.18.1 for a scoped WASAPI change. Explicit period requests use the device's mix format and `IAudioClient3`. If the driver rejects the request, OpenLab reopens the stream with the legacy default. Default streams and diagnostic loopback retain the upstream path. Preview packaging includes the upstream Apache-2.0 license and the provenance notice. [Microsoft low-latency audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)

| Dependency | Use |
| --- | --- |
| Serde 1.0.230, serde_json 1.0.157 | Versioned, validated, size-limited JSON manifests. [Serde](https://github.com/serde-rs/serde), [serde_json](https://github.com/serde-rs/json). |
| UUID 1.29.3 | Anonymous project, track, clip and owned asset IDs. [UUID](https://github.com/uuid-rs/uuid). |
| tempfile 3.27.0 | Sync staged files on the target volume, replace manifests atomically and publish new WAVs without clobbering an existing file. [tempfile](https://github.com/Stebalien/tempfile). |
| rfd 0.17.2 | Native Windows open and save dialogs with window ownership and no default backend features. MIT. [rfd](https://github.com/PolyMeilex/rfd). |

## Creative studio additions

The audio analysis worker uses pinned ebur128 0.1.10 (MIT) with integrated loudness, true peak, sample peak and the bounded histogram option. Mono and stereo files are measured with their actual layout. Windows executable resources are compiled at build time by winresource 0.1.34 (MIT), with default features disabled. The build uses the installed Windows SDK. The dependency lock advances pin-project-lite from yanked 0.2.18 to 0.2.19. [Meter API](https://docs.rs/ebur128/0.1.10/ebur128/struct.EbuR128.html) · [Windows resource compiler helper](https://docs.rs/winresource/0.1.34/winresource/)

The monophonic pitch estimator is an original implementation of a normalized difference method inspired by YIN. It runs locally and loads no model or external audio. The Night Drive MIDI parts, cover artwork and application icon were authored for this project. [De Cheveigné and Kawahara, 2002](https://pubmed.ncbi.nlm.nih.gov/12002874/)

## Vocal production additions

OpenPitch uses audio-stretch 0.1.0 (MIT), NeoDSP's Rust port of Signalsmith Stretch 1.3.2 for exact-length phase-vocoder processing with optional formant compensation. OpenTune uses OpenLab’s pitch-synchronous overlap-add renderer. Retain the upstream attribution notice in binary packaging. Pitch detection uses the existing OpenLab implementation inspired by YIN. The factory chains are original parameter combinations built from OpenLab's stock DSP. DISTRHO MVerb from DPF Plugins v1.7 is an external QA module. The preview does not redistribute it. [audio-stretch](https://docs.rs/audio-stretch/0.1.0/audio_stretch/) · [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) · [DPF Plugins v1.7](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7)

Clip Denoise uses pinned nnnoiseless 0.5.2 (BSD-3-Clause), a Rust port of Xiph's RNNoise with embedded weights. OpenLab disables the dependency's CLI, C API and training features. Workers use the existing RustFFT and band-limited sample-rate converter. The preview packaging script includes the crate's upstream notice. [nnnoiseless 0.5.2](https://docs.rs/crate/nnnoiseless/0.5.2) · [Xiph RNNoise](https://github.com/xiph/rnnoise)

## M2 and M3 additions

Midly 0.5.3 provides strict Standard MIDI File parsing and writing with default parallel parsing disabled. The locked release declares Unlicense. The Windows dependency policy allows that license for Midly. CLAP Extensions 0.2.0 supplies the audio-port queries in the isolated offline worker and declares MIT OR Apache-2.0. [Midly](https://github.com/kovaxis/midly) · [Clack](https://github.com/prokopyl/clack)

The stock filter coefficients follow the W3C Audio EQ Cookbook by Robert Bristow-Johnson. The effects and instruments use numeric synthesis without external audio samples. [Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/)
