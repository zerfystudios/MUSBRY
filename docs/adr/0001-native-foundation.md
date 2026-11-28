# ADR 0001 — Native foundation

**Status** · Adopted for the M0 spike. Final renderer and audio backends are open.

Build an independent Windows x64 Rust workspace with eframe/egui, CPAL/WASAPI shared, an rtrb SPSC queue, and Hound for short WAV files. Pin the toolchain and lockfile. Keep native UI, audio IO and storage ownership separate. Limit the diagnostic to short capture and audition so the data path can be evaluated independently of a timeline.

Use eframe's Glow/OpenGL renderer for M0. It reduced measured idle working set from 185–210 MiB with wgpu/Direct3D 12 to 75–95 MiB on the development machine. Keep Direct3D 12 selectable at build time for driver coverage and future waveform/mixer benchmarks.

Transit is a useful reference for native Rust DAWs and audio benchmarks. Its alpha lifecycle and existing interaction, project and platform decisions would need deeper review before reuse. REAPER and BandLab can inform user expectations. Both have proprietary implementations. Keep OpenLab's code, DSP, assets and visuals original.

Measure startup and memory first on the available machine. Validate hardware endpoints and include a 4 GB system and the specification's baseline before making performance or compatibility claims. Keep ASIO and exclusive mode out of build features until driver/device verification and distribution review.
