# ADR 0003 — Frame timeline and project recovery

**Status** · Adopted for the first M1 studio.

A project is a folder containing the schema 1 `Project.openlab` JSON manifest. The manifest stores the sample rate, UUIDs, asset lengths/channels, tracks, clip starts in sample frames, gain and mute. WAV paths are derived from UUIDs inside `Media/`. Opening a project acquires a local write lock for its lifetime. `Peaks/`, `Presets/` and `Renders/` are reserved workspace folders.

Each edit stages and syncs a validated snapshot, then replaces `Recovery/Autosave.openlab` on the same volume. Manual Save stages and replaces the primary manifest. On reopen, a newer valid autosave is loaded into memory, marked unsaved and announced. A missing or damaged primary can also use a valid autosave. The recovered snapshot stays out of the primary manifest until Save. A readable, unattached managed WAV can be added as a recovery take. Its previous timeline offset is unavailable after a crash.

WAV imports copy source bytes into managed storage before a manifest references them. WAV export stages a new file next to the requested destination and refuses to overwrite an existing file. Removing a clip retains the project-owned WAV. The file model uses classic RIFF and validates the maximum stereo float32 timeline extent.

The realtime reader and offline exporter share one block mixer. Multi-rate conversion, synchronized overdubbing, waveform caching, full undo and multiple recovery generations require later implementation and testing.
