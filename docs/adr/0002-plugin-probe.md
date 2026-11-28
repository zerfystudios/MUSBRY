# ADR 0002 — Plugin scan and initialization

**Status** · Adopted for the M0 spike. Processing backend and isolation design remain open.

Use Clack for CLAP and Coupler's generated VST3 bindings with a narrow unsafe Win32/COM boundary. Use a disposable child process per candidate. Check the PE header before loading. The worker uses the module directory and Windows system directory for initialization-time dependency resolution. Only explicit user-selected plugins or scan roots are loaded.

Nexus documents the same CLAP and VST3 binding choices and supports reference evaluation. Keep OpenLab's probe small so the lifecycle and licensing surface are reviewable. Pursue processing isolation independently because a callback-safe IPC protocol adds block scheduling and latency concerns. A child process provides fault isolation from the supervisor and still runs native code with user permissions.
