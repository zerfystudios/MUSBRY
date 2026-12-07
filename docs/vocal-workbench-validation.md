# Vocal workbench validation

Windows x64 preview, December 7, 2026. OpenLab uses a track FX shortcut, colored audio lanes, subdivisions and a bottom workbench for the stock rack, pitch tools and external plugins. The layout borrows the track-to-effects workflow described by BandLab and uses OpenLab's own graphics, colors and native controls. [BandLab effects workflow](https://help.bandlab.com/hc/en-us/articles/115002945473-Adding-Effects)

![OpenPitch in the Windows studio](images/vocal-workbench.png)

## Signal processing

OpenTune detects sustained monophonic note regions, then moves each detected note center toward the nearest note in a chromatic, major or minor scale. Amount controls the degree of correction. The transition controls how quickly the rendered region blends into neighboring dry audio. OpenPitch shows these same regions as editable notes with independent semitone or fine pitch offsets. It supports note dragging, optional formant compensation and same-length rendering. Both share the open-source Rust port of Signalsmith Stretch. [audio-stretch 0.1.0](https://docs.rs/audio-stretch/0.1.0/audio_stretch/) · [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch)

Project schema 4 adds an optional processed asset and frame offset to clips. The original media remains in the session. Hear original/processed is a durable source toggle with undo. Clip movement, trimming, fades, splitting, the waveform and offline/real-time mixdown use the chosen source without shifting the clip on the timeline. Each subsequent pitch render starts from the dry audio. External plugin renders take the currently audible source, so they can follow a pitch render. Saving and reopening retains the audio and bypass state.

Eight factory racks combine existing OpenLab filters, equalizer, compressor, saturation and delay. They load as a single undo step and can be saved as portable rack presets.

## Vocal key detection

**Analyze pitch** uses the selected clip’s sustained pitch regions to estimate a major or natural minor key. It compares a duration-weighted pitch-class histogram with major and minor key profiles and gives some weight to phrase endings. Shorter stable notes can contribute to key detection even when they are too brief for individual pitch edits. OpenTune selects the best-fitting key from at least two distinct pitch classes when the scores support a tonal match. Sparse and ambiguous phrases are marked **Best guess**, with a nearby alternative offered when available. If the audio does not support a tonal suggestion, the current setting stays selected and Chromatic remains available. The selected root and scale appear in OpenTune and remain editable. **Apply vocal tuning** still renders the correction as a separate step. [Key-finding profiles and correlation](https://rnhart.net/articles/key-finding/)

## Third-party effect support

The Plugins dock imports an installed Windows x64 VST3 or CLAP module into a local catalog. The worker probes module lifecycle outside the studio process. A different isolated render then processes the selected clip at the module's default settings, with a 30-second bound. It publishes owned audio only after the worker succeeds. The current host supports compatible stereo effects, with mono clips duplicated into a stereo source. The result retains the input duration.

## Measured results

- The Windows smoke fixture contained notes at 429.00 and 339.00 Hz. The OpenTune WAV measured 440.22 and 330.58 Hz. Moving only the first region up one semitone in OpenPitch measured 454.68 and 339.00 Hz. Each file kept its 96,000-frame duration at 48 kHz.
- The native plugin import loaded the Windows x64 VST3 and CLAP versions of the open-source DISTRHO MVerb. Both produced identical stereo samples and a mean absolute change of 0.0678494 from the dry input, with audible output after the dry fixture's last note. Both kept the input frame count.
- The Rust integration test also verified trimmed/split processed offsets, save/reopen, dry playback, undo, and cancellation without publishing a partial pitch file. The factory-chain test validates all eight chains and checks that each changes a signal.

## Acceptance limits

- OpenTune and OpenPitch run on existing mono or single-line stereo clips up to two minutes. Realtime microphone correction, polyphonic note separation, dedicated timing tools, pitch contour editing, and editable recall of pitch drafts remain open. Rendered audio itself survives reopening. The test signals establish pitch and timing changes. Listening validation on musical vocals remains pending.
- Live VST3/CLAP inserts and instruments, third-party plugin editors, saved plugin state and automation, PDC, automatic tail extension, and VST2 remain open. Plugin code runs under the local user's account in a separate supervised process.
- This unsigned internal ZIP includes the application, plugin worker and diagnostic. External plugin binaries are separately installed. [DPF Plugins v1.7](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7)
