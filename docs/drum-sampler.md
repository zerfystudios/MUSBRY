# Drum rack and sampler

Add a **Drum track** to open its 16-step rack. Select the first bar and click steps to place or remove triggers. Drag the rack’s right edge wider to reveal additional complete 16-step bars in the same pattern. Window resizing changes the visible range and keeps the saved steps. Right-click a lit step to edit velocity. Open the rack again from **Clip controls → Drum sequencer**. The main transport plays the pattern where its steps sit in the arrangement.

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

## Per-sound piano roll

Click **Roll** on a drum channel, or **Open piano roll** in its sampler. The roll edits the same events as that channel’s step row. C5 triggers the source at its current sampler pitch. Other keys transpose it. Drawn notes gate the sample to the note length with a short release. Steps entered directly in the rack keep one-shot playback.

- **Draw** adds notes. Drag a note’s body to move it in time or pitch and drag the right edge to resize it. Right-click a note to erase it.
- **Select** draws a selection box. Ctrl-click adds or removes individual notes from the selection. Click the piano keys to audition the channel at that pitch.
- Set **Snap** to choose a beat division or edit freely. **Quantize** snaps selected starts. Change the bar, visible span, or lowest key to navigate.
- Click or drag a note’s marker in the **Velocity** lane to set its velocity.
- Ctrl+A selects this sound’s notes. Ctrl+C, Ctrl+X and Ctrl+V copy, cut and paste. Ctrl+D duplicates the selection after its last note. Use arrows to nudge or transpose, Delete to erase selected notes, and Ctrl+Z to undo.
- The note pitch and channel assignment are saved in the OpenLab project. MIDI export still carries the drum channel’s trigger key. Use WAV export to transfer the pitched sound.

Slide notes, articulation lanes beyond velocity, chord stamping, and FL Studio’s specialized note-processing tools remain open. The sampler still uses one-shot sources and resamples them for pitch. Dedicated pattern looping, sample loop points, independent time stretching, slice markers and per-channel external mixer routing remain open.
