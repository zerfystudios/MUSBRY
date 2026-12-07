# Drum rack and sampler

Add a **Drum track** to open its 16-step rack. Select a bar and click steps to place or remove triggers. Right-click a lit step to edit velocity. Open the rack again from **Clip controls → Drum sequencer**. The main transport plays the pattern where its steps sit in the arrangement.

| Control | What it does |
| --- | --- |
| **Add stock sound** | Adds an independent channel using one of the built-in drum voices. |
| **Add WAV channel** | Copies a local mono or stereo WAV into the project and adds a channel. |
| **Replace WAV**, **Use stock sound** | Changes the selected sound while preserving its MIDI key and programmed steps. |
| **Preview sound** | Auditions the channel’s processed sound, including its pitch, level, trim, and fades. |
| **Start**, **End**, **Fade in**, **Fade out** | Select a source range and apply fades as percentages of the one-shot. |
| **Pitch**, **Gain**, **Pan** | Transposes by changing playback speed. Gain, pan and step velocity adjust the resulting signal. |
| **Reverse**, **Normalize**, **Remove DC offset**, **Invert polarity**, **Swap stereo** | Applies the selected operations to the trimmed sound before it is triggered. |

WAV sources can be up to 10 seconds. OpenLab stores a project-rate copy and keeps the original file. The project caps its unprocessed drum sample cache at 64 MiB. The waveform shows the source and trim markers. A sample plays as a one-shot for each trigger. The selected track’s effects and routing apply in arrangement playback and exports.

Channel edits use project undo and redo. Moving between stock and WAV sources preserves the channel’s pattern. Existing projects keep their legacy generated drums until the kit is edited. Standard MIDI export carries the channel’s note number, timing and velocity. The OpenLab project stores the custom WAV and sampler settings.

Dedicated pattern looping, loop points, independent time stretching, slice markers and per-channel external mixer routing remain open.
