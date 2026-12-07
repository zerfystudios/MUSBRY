# OpenLab 1.0 requirements

The *OpenLab 1.0 Development Specification*, revision 01, November 28, 2026, is the requirements authority. This index links its section numbers and IDs to delivery milestones. The milestone checklist carries verification status. Prototypes provide engineering evidence without closing the corresponding 1.0 requirements.

The *OpenLab 1.0 Business Plan* is context for this engineering increment. Its proposed welcome-screen and website sponsorship exception conflicts with the development specification's no-ads rule. The policy decision remains open for the owner. Checkout, sponsorships, and website operations are outside Milestone 0.

| Spec | Requirement | First milestone |
| --- | --- | --- |
| §01 | Free core production, local-first native Rust desktop, offline saving, original UI/DSP, user-controlled models | M0–M6 |
| §03 | Purple/blue identity, dark tokens, accessible styling, original production logos, icon sizes, splash and installer assets | M0, M6 |
| §04 | Home, arrangement, transport, settings, library, context editor and mixer, Standard/Advanced modes and configurable shortcuts | M1–M4 |
| R-01 | Capture and monitor with device/channel selection, multitrack arm, meters, count-in, click, loop/punch, latency and resilient disk capture | M0–M2 |
| R-02 | Tracks, editing, waveforms, rulers, transport, tempo, clip time/stretch, takes, comping, silence tools and retrospective capture | M1–M2 |
| R-03 | Transactional undo/redo, focus and context interactions, end-to-end record/edit/reopen/export | M1–M2 |
| E-01 | Frame-based transport and tempo map, compiled graph and offline parity, routing/sends/sidechain and cycle detection | M1–M3 |
| E-02 | Allocation-free callbacks, bounded SPSC queues, safe graph handoff, workers, smoothing and sample-offset events | M0–M3 |
| E-03 | Device resilience, loopback calibration, drift and plugin latency compensation, transport resets, metrics | M0–M3 |
| E-04 | Supported sample rates and buffer choices, audited resampling, numeric safeguards, streaming, export tails and dither | M0–M3 |
| F-01 | 52 distinct stock processors across dynamics, EQ, reverb, modulation, delay, tone, guitar, vocal, utility and analysis | M3–M5 |
| F-02 | Shared native processor lifecycle and parameter/state/automation contract | M3 |
| F-03 | 100+ original factory presets plus signal, stability and listening evidence for each processor | M3–M5 |
| V-01 | VST3/CLAP discovery, isolated scanning, timeouts, metadata, rescan and fingerprint/blacklist | M0, M3 |
| V-02 | Native plugin lifecycle and editor, DSP, instruments, routing, events, automation, state, latency and offline rendering | M0, M3 |
| V-03 | Processing isolation, crash handling, missing plugin state and frozen playback | M3 |
| P-01 | OpenTune realtime correction with voiced detection, scale, retune and formant settings, measured latency | M4 |
| P-02 | OpenPitch non-destructive manual pitch, timing and formant editing with A/B and confidence | M4 |
| P-03 | OpenHarmony, OpenVoice, OpenClean and vocal alignment | M4 |
| M-01 | Hardware/virtual MIDI, piano roll, SMF, note recovery and sample-accurate timing | M2–M3 |
| M-02 | OpenSynth, OpenSampler, OpenDrums, licensed factory sounds and loops | M3 |
| M-03 | Chords, scales, arrangement and editable audio-to-MIDI and creative tools | M3–M5 |
| X-01 | Track mixer, meters, routing, sends, groups, automation and reversible freeze | M2–M3 |
| X-02 | OpenMix analysis, conservative proposed changes, loudness-matched preview and reversible apply | M5 |
| X-03 | OpenMaster eight profiles, OpenReference, BS.1770 loudness, true peak, target controls and dither | M5 |
| A-01 | OpenSplit four-stem local separation and validated seven-stem target | M5 |
| A-02 | OpenMIDI local editable transcription, OpenClean and optional local lyric transcription | M4–M5 |
| A-03 | Validated preset suggestions/refinement, OpenCompose/OpenStarter and OpenLoops | M5 |
| A-04 | Bounded, cancellable local workers and explicit verified model downloads | M5 |
| I-01 | Official exports and manual migration workflow, conditional authorized preset links | M4 |
| I-02 | Migration wizard for audio, MIDI, timing and preset mappings with audition | M4 |
| I-03 | Versioned source-to-target registry, unit conversions, confidence and gap reports | M4 |
| I-04 | Versioned portable `.olpreset` JSON and bounded safe validation | M3–M4 |
| D-01 | Versioned directory project, UUIDs, assets, manifest and optional portable archive | M1–M2 |
| D-02 | Atomic save, journal, snapshots, recoverable chunks and failure handling | M1 |
| D-03 | Owned media, relinking, regenerable caches and safe portable archives | M1–M4 |
| D-04 | Required audio/MIDI import and export formats, stems, cancellation and offline graph | M1–M6 |
| C-01 | Offline local library, licensed starter packs and optional curated community catalog | M4–M6 |
| C-02 | Lyrics, chords and transport-linked songwriting tools with text export | M4 |
| C-03 | Six themes, safe theme import/export, layouts, scaling, shortcuts, contrast and reduced motion | M4 |
| Q-01 | Startup, idle memory, real hardware xrun/latency targets, long sessions and performance mode | M0–M6 |
| Q-02 | Local privacy defaults, validated untrusted data, no telemetry by default and verified artifacts | M0–M6 |
| Q-03 | Keyboard, screen reader, contrast, scale, DPI and Windows failure handling | M0–M6 |
| §18 | G1–G6, objective tests, device and plugin matrices, failure injection and real-world usability | M0–M6 |
| §20 | Premium production equivalents subject to real acceptance and documented gaps | M3–M6 |
| §21 | Windows packaging, open-source release, legal clearance, compatibility, accessibility and go/no-go | M6 |

Conditional integration decisions stay open for preset links and authorized project schema, seven distinct stems and model quality, unsupported hardware modes, model and pack distribution, and community catalog operations. Scope changes require owner approval. Conversational AI Engineer, streaming workspace, real-time collaboration, mobile/macOS/Linux releases, distribution, paid marketing services and the full public plugin SDK are deferred by the specification.

The [M2/M3 validation report](m2-m3-validation.md) records evidence for the delivered slices of R-02/R-03, X-01, M-01/M-02, F-01/F-02 and V-01/V-02. The [creative studio validation](creative-studio-validation.md) covers further R-02, I-04, C-02/C-03, X-01/X-03, A-02, M-03 and internal packaging work. The [vocal workbench validation](vocal-workbench-validation.md) covers offline P-01/P-02, factory F-03 racks, and native V-01/V-02 clip import and rendering. The [development checklist](milestones.md) tracks the remaining acceptance gates.
