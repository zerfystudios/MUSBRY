# ADR 0004 — Track graph and offline plugin boundary

**Status** · Adopted for this M2/M3 increment.

Schema 2 stores clip source ranges, alternate-take IDs, track destination, frame-based gain points and notes, and ordered typed effect settings. A validated snapshot is the unit of undo. Undo and redo write fresh monotonic autosave revisions. Retain previously owned WAVs even when undo removes their clips. A schema 1 project opens with full-length clip regions and neutral mixer defaults.

Build the bus graph once per playback or render. Mix routed stereo in leaf-to-master order. Run inserts before fader, balance and route. Freeze prints a source lane's pre-fader audio into owned media and leaves downstream controls live. Stateful stock inserts derive seek state by prerolling from the earliest relevant source frame. This favors repeatable signal results and can increase seek preparation time on long sessions.

Keep third-party plugin code in a disposable worker. The offline diagnostic restricts negotiation to one stereo input and one stereo output and publishes a validated WAV only after the worker succeeds. The native studio rack currently hosts stock processors. Integrating external processors with live tracks requires a separately tested block IPC protocol, state snapshots, transport and latency accounting.
