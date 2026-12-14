# MUSBRY

<img src="assets/brand/musbry-256.png" width="72" height="72" alt="MUSBRY berry mark">

**Music without limits.**

MUSBRY is a Windows-first, native Rust digital audio workstation in development. This build records, edits, and mixes a portable local project. It also plays MIDI through a built-in synth or drum sequencer and processes tracks through a stock effects rack.

MUSBRY exists so anyone can record, produce, and mix music regardless of budget. The project will always be free and fully open source, with every feature available without a paywall.

**Bring the plugins you already use.** MUSBRY imports compatible 64-bit Windows **VST3** and **CLAP** audio effects for offline clip processing. See [Use your own plugins](#use-your-own-plugins).

![MUSBRY playing the original Night Drive session](docs/images/console.png)

## Build on Windows x64

Install [Rustup](https://rust-lang.org/install/) and Visual Studio Build Tools with the MSVC x64 toolset and a Windows SDK. The repository pins Rust and the dependency lockfile. The prototype uses eframe with OpenGL by default. The optional Direct3D 12 build is documented with the renderer measurements.

```powershell
cargo build --release --workspace --locked
.\target\release\musbry.exe
```

## Explore the studio

Choose **Create Night Drive session** on the home screen to save a playable, four-track song. Its original drum, bass, keys and lead parts are editable in the sequencer and piano roll. You can also reopen a recent project or start with an empty arrangement.

- **Arrangement** shows source waveforms for imported and recorded audio. Select a clip and choose **MIDI → Extract melody from clip** to turn a dry, single-note vocal or instrumental line into a separate editable synth track.
- **Mix console** puts track gain, pan, mute, solo, routing and stock inserts together. Move clips, edit MIDI and change stock FX or mixer settings while the arrangement plays. The status bar shows input and backing output peaks while recording. The effects rack can save and recall an ordered stock chain as a local `.olpreset`.
- **Songbook** stores lyrics, notes and chords in timestamped sections. Clicking a section moves the playhead during editing or playback. Edit history, autosave and text export include your writing.
- **Mastering** measures the complete project and a local reference WAV. Audition both at matched loudness, or export a stereo WAV with a single gain adjustment based on the measured loudness and peak ceiling. The reference stays separate from your mix.
- The **Theme** menu has nine built-in palettes. **FruityLab** uses blue-green slate, muted track colors and lime accents. **ProLab** uses silver toolbars, a light gray timeline and colorful regions. **Logistical** uses silver controls over a graphite workspace with blue audio regions. Your choice and up to five recent project paths are kept locally. **Clear list** removes the home screen history.

## Vocal production

- Select an audio clip and open **Vocal pitch**. For a pronounced tuned-vocal effect, choose the song’s key or run **Analyze pitch** for a vocal key estimate. Click **Hard snap** and **Apply vocal tuning**. **Hard snap** sets 100% strength and 0 ms retune. Increase retune time or lower the amount for a softer effect. In **OpenPitch**, analyze first, then drag or transpose individual notes. **Hear original** and **Hear processed** let you compare on the same timeline clip.
- Open **FX** on a track header or choose **FX rack** in the bottom dock. **Factory chains** includes eight original combinations for vocals, drums, bass, keys, guitar and mix bus. Loading a chain replaces the current stock rack as a single undoable edit.

See the [arrangement layout and vocal panel](docs/arrangement-layout.md).

**Laroi Preset** and **midwxst** use seven native stock effects to recreate the supplied vocal chains. **midwxst** uses 31% reverb mix, 21% size and 10% tone. Open a track’s **FX rack → Factory chains** to load either preset. [Settings and effect mapping](docs/laroi-preset.md)

Right-click a recorded or imported vocal clip while stopped and choose **Denoise**. MUSBRY reduces hiss, hum, and other steady background noise locally, keeps the original WAV, and applies the result as one undoable edit. Existing pitch and plugin processing stays in the signal path. The vocal rack includes compressor **Mix** and **Makeup**, de-esser **Split band** and **Range**, gate **Hold** and **Range**, and room reverb **Pre-delay**.

## Use your own plugins

1. Open **Plugins** and import a compatible Windows x64 `.vst3` file or bundle, or a `.clap` file, from your existing collection.
2. Select an audio clip and choose **Render plugin to clip**. The plugin's default settings process up to 30 seconds of the audible clip offline, and the render is saved alongside the original audio.

This preview targets stereo audio effects. Live plugin inserts, third-party editors and VST2 remain on the [development checklist](docs/milestones.md).

## First project

1. Click **New project** and choose a name and location. MUSBRY creates a `.musbry` folder. To reopen it, choose `Project.musbry` inside that folder.
2. Click **Record**, then **Stop** to keep the take. Existing tracks play under the recording. Use **M** on a track or **Mute** in the mix console to change what you hear for that take. Import a WAV or drop a WAV or Standard MIDI File into the arrangement. Click or drag the ruler to move the playhead before or during playback. The **Bars** button switches to elapsed time.
3. Drag audio clips along the timeline or onto another unfrozen audio track. Drag a track’s name up or down to reorder it. Each track header has FX, mute, solo, gain and pan controls. Select a clip and open **Clip controls** for trim, split and other edits. **Play** auditions the arrangement from the playhead. **Rewind** jumps to the beginning.
4. Click **Save** or press **Ctrl+S**. **Export WAV** creates a new stereo float32 WAV from frame zero through the end of the arrangement.

Select your vocal track, load a chain in **FX rack**, and enable **Live OpenTune** in the recording toolbar. Your headphones carry OpenTune and the track’s enabled stock effects, including delay and stereo reverb. Use **Monitor track FX** to switch the rack in or out of the headphone mix, or set correction to 0% to hear the stock effects without pitch correction. The take stays dry and plays back through the track’s rack. [Live OpenTune and latency](docs/vocal-workbench-validation.md#live-monitoring)

The first WAV you import estimates the project BPM and musical key. You can edit both in the transport. The tempo sets the bar ruler and the MIDI and drum grids. [First-import BPM and key](docs/project-tempo-key.md)

Open **Audio settings** on the home screen or with the transport stopped. Pick a recording input and playback output, or leave either on **Windows default**. For a mic plugged into input 2 of an interface, choose **Mono · channel 2** and click **Apply devices**. This routes that channel to Live OpenTune and records a dry mono WAV. **Automatic** records the first stereo pair on multichannel devices and monitors its first channel. MUSBRY remembers these choices on this computer. After reconnecting an interface, use **Refresh devices**.

For low-latency monitoring, set **Input buffer** and **Output buffer** to **Lowest available**, apply the settings, and turn on **Live OpenTune**. The status bar shows the active device periods in frames and milliseconds. If you hear clicks or interruptions, try a larger period or **Automatic**. Windows drivers determine which periods are available. Live OpenTune adds about 9.5 ms of DSP delay, with additional time from the device and audio queues. [Audio validation](docs/m1-validation.md)

New projects start at the selected output's rate, with a 48 kHz fallback for offline work. Import mono or stereo WAVs from 8 to 192 kHz, including 44.1 kHz and 32 kHz. MUSBRY makes a project-rate copy and preserves the original file. Recording and playback also convert between project and device rates within that range. Captured takes stay anchored to where recording started. Import, freeze and offline rendering require stopped transport. After an interrupted session, the app can open a newer autosave for review and offer a **Recover take** button for readable recordings outside the manifest.

## Edit, mix, and play instruments

- Select a clip and set the playhead to split, trim, or move it. **Clip edit** also offers short fades and duplication. Record again at the same frame on an audio track to add an alternate under **Takes**.
- Select a track for pan, solo, gain automation, and inserts. Add a **Bus** from **Add track** and choose it in another track’s **Output** menu. **Freeze track** prints the originals and inserts to a managed WAV while leaving mixer controls available. **Unfreeze** restores the live sources.
- Add a **Synth track** to open the piano roll, or add a **Drum track** to open the 16-step rack. Click a drum step to toggle it and right-click a lit step to set velocity. Widen the right edge of the sequencer to reveal more 16-step bars. Use **Add stock sound** or **Add WAV channel** to expand the kit. Click a channel’s sound name to open its sampler. Click **Roll** for that sound’s pitched notes, lengths, and velocity. The **MIDI** menu imports and exports Standard MIDI Files. [Drum sampler controls](docs/drum-sampler.md)
- **Ctrl-click** audio clips to build a selection across tracks, then drag any selected clip to move the group. MUSBRY keeps the spacing between clips. Press **Delete** to remove the selected clips and **Ctrl+Z** to undo the edit.
- Press **Ctrl+C** to copy and **Ctrl+V** to paste at the playhead. Leave the group selected to paste into the same lanes, or choose a destination audio track. The right-click copy and paste commands also work for groups and paste at the clicked time. Copies keep their trims, fades, and pitch renders.
- Double-click a track name, select the track and press **F2**, or right-click its header and choose **Rename track**. Press **Enter** to save the name or **Esc** to cancel. The same menu has **Duplicate track**. Selecting a header and using **Ctrl+C** and **Ctrl+V** copies whole tracks within the project.
- Enable **Paint repeats** in **Clip controls**, then right-drag an audio clip to place consecutive copies at its edited length. One undo removes the stroke.
- Click a track header and press **Delete** to remove the track. Press **Ctrl+Z** or **Ctrl+Shift+Z** to undo or redo edits within the open session. MUSBRY keeps all project-owned source WAVs.

Run `musbry.exe --audio-check` to open the original standalone device diagnostic.

### Open an older session

Use **Open project**, select **All files**, and choose the existing `Project` manifest inside the session folder. Saving and recovery use that session's original filenames. Existing `.olpreset` racks also open in MUSBRY. Windows preferences live in `%LOCALAPPDATA%\MUSBRY`. To bring over preferences from an older installation, copy its preference files into that folder.

The [development checklist](docs/milestones.md) lists what's been verified and what remains open. See the [requirements index](docs/requirements.md), [architecture](docs/architecture.md), [dependency evaluation](docs/dependencies.md), and [editing, mixing, and instrument validation](docs/m2-m3-validation.md), and the [creative studio preview report](docs/creative-studio-validation.md).

## License

MUSBRY's source code is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE). Vendored dependencies retain their own licenses and notices.
