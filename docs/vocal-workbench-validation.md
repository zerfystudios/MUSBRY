# Vocal workbench validation

Windows x64 preview, December 7, 2026. OpenLab uses a track FX shortcut, colored audio lanes, subdivisions and a bottom workbench for the stock rack, pitch tools and external plugins. The layout borrows the track-to-effects workflow described by BandLab and uses OpenLab's own graphics, colors and native controls. [BandLab effects workflow](https://help.bandlab.com/hc/en-us/articles/115002945473-Adding-Effects)

![OpenPitch in the Windows studio](images/vocal-workbench.png)

## Signal processing

OpenTune measures the monophonic pitch contour every 5 ms and snaps it toward the chromatic, major or minor scale. Amount controls how far pitch moves. Retune time controls how quickly the correction responds. **Hard snap** sets 100% correction and 0 ms retune. Pitch-synchronous overlap-add places voiced waveform grains at the corrected pitch while keeping clip duration. **Preserve formants** keeps the waveform shape inside each grain, and unvoiced sections are copied dry with short voiced-edge ramps. OpenPitch still edits sustained note regions with separate semitone offsets, transition and formant compensation. [Time-domain pitch-synchronous overlap-add](https://www.isca-archive.org/interspeech_2005/cabral05_interspeech.pdf)

OpenPitch uses the open-source Rust port of Signalsmith Stretch. [audio-stretch 0.1.0](https://docs.rs/audio-stretch/0.1.0/audio_stretch/) · [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch)

Project schema 4 adds an optional processed asset and frame offset to clips. The original media remains in the session. Hear original/processed is a durable source toggle with undo. Clip movement, trimming, fades, splitting, the waveform and offline/real-time mixdown use the chosen source without shifting the clip on the timeline. Each subsequent pitch render starts from the dry audio. External plugin renders take the currently audible source, so they can follow a pitch render. Saving and reopening retains the audio and bypass state.

## Denoise

Right-click a vocal audio clip in Arrangement while stopped and choose **Denoise**. OpenLab estimates a stationary noise profile where the recording contains suitable material, then runs RNNoise locally. The background job can be cancelled. The mix retains more of the input when the model detects voicing so sustained notes and consonants keep their character. The result keeps the selected trim, timing, fades, sample rate and channel layout.

Schema 9 stores a cleaned dry source alongside the original WAV and the existing optional rendered source. When a clip already has a pitch or plugin render, Denoise also cleans that version and preserves its bypass state. Pitch analysis and subsequent pitch renders use the cleaned dry take. Trim, split, duplicate, copy and paint edits carry the cleaned source. Undo restores both pre-denoise source references in one step. Existing projects load with their existing source selections.

The denoiser targets stationary background sound on isolated vocal recordings. Overlapping voices, music, strong room reflections and extremely quiet syllables still need broader listening validation. The Rust regression measures power reduction on hiss and 120 Hz hum and verifies voiced alignment and stereo separation at 44.1, 48 and 96 kHz. In a separate controlled run with two Windows synthesized voices, added hiss and 120 Hz hum, the release engine reduced the noise in gaps by 14.9 dB and reduced total error against the clean references by 4.8 to 5.0 dB.

## Stock vocal controls

- **Digital Compressor** uses linked stereo gain, an adjustable knee, makeup gain, and a dry/wet mix for parallel compression.
- **Noise Gate** keeps an adjustable hold time before gain falls toward the closed range. A limited range can leave some room tone between phrases.
- **De-Esser** tracks the high-frequency envelope. **Split band** attenuates the highs during sibilance. Turn it off for wideband operation. **Range** caps gain reduction in either mode.
- **Room Reverb** delays the wet input with **Pre-delay** while keeping the dry vocal in place.

The **Add stock effect** menu uses independent vocal starting points. Laroi Preset, midwxst, and older saved racks retain their existing settings by default. The same DSP runs in the track mix, render, and live stock rack.

Eight factory racks combine existing OpenLab filters, equalizer, compressor, saturation and delay. They load as a single undo step and can be saved as portable rack presets.

## Live monitoring

Enable **Live OpenTune** to hear the mic through the playback device in **Audio settings**. Choosing a mono channel feeds that input to both the tuner and the dry recorder. Automatic capture monitors channel 1 and records up to two channels. Key, correction amount and retune time follow the OpenTune controls in both preview and recording. The toolbar shows the active correction percentage. **Monitor level** and the toggle can change during a take. Backing track mutes only affect the backing. For headphones, disable any direct-monitor blend on the interface if you hear both dry and tuned voices.

**Monitor track FX** follows the selected audio track during preview and stays on the take’s track during recording. It runs the enabled stock inserts in rack order after OpenTune. The headphone bypass leaves playback effects and the dry recording intact. The return goes directly to the selected output alongside the backing, with its own monitor level. Bus inserts and clip-rendered plug-ins remain playback processing.

The Windows smoke test loaded the seven-stage Laroi rack while monitoring, bypassed and restored one insert in preview, and bypassed and restored the entire headphone rack during a take. It verified continuing OpenTune correction, dry mono clip storage and all seven enabled inserts on the saved playback track. A generated 520 Hz microphone fixture verified low-pass attenuation, stereo reverb output and recovery of the original monitor level after bypass.

The live processor uses a trailing pitch detector and two interpolated read heads that crossfade at the detected period. A bounded clock-matching queue feeds the output callback and drops stale monitor samples on overrun. The nominal DSP delay was measured at 9.5 ms at 8, 44.1, 48 and 192 kHz with a sample-rounded test impulse. Voiced correction varies the read position within a pitch cycle. The Windows endpoint periods, device buffers and converters add round-trip delay. Physical round-trip timing still needs a cabled measurement. [Windows low-latency audio](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio) · [Low-latency pitch tracking for vocal effects](https://dafx10.iem.at/proceedings/papers/VonDemKnesebeckZoelzer_DAFx10_P102.pdf)

Rust fixtures measure pitch correction on both sides of a scale note, including 106 Hz to 110.00 Hz, 448 Hz to 439.45 Hz and a 44.1-to-48 kHz monitor path that tunes 429 Hz to 439.68 Hz. They also exercise impulse delay, monitor recovery after an overrun, and continuous monitoring as the correction amount changes from 0% through intermediate and full strength. The Windows smoke test verified preview before recording, 36% correction carried into the take, and changes to 0% and 83% during that take. It also enabled monitoring mid-take in an empty project. In the 44.1 kHz project, the 32 kHz backing could be muted independently, and the take stayed dry. The 70–1,050 Hz detector targets a single vocal, and the live return uses a simpler shifter than the offline renderer. Offline formant compensation is available through **Apply vocal tuning**.

## Vocal key detection

**Analyze pitch** uses the selected clip’s sustained pitch regions to estimate a major or natural minor key. It compares a duration-weighted pitch-class histogram with major and minor key profiles and gives some weight to phrase endings. Shorter stable notes can contribute to key detection even when they are too brief for individual pitch edits. OpenTune selects the best-fitting key from at least two distinct pitch classes when the scores support a tonal match. Sparse and ambiguous phrases are marked **Best guess**, with a nearby alternative offered when available. If the audio does not support a tonal suggestion, the current setting stays selected and Chromatic remains available. The selected root and scale appear in OpenTune and remain editable. OpenTune starts in the project key when one is available and the tuning key has yet to be selected. **Apply vocal tuning** tracks and renders the clip even if **Analyze pitch** was skipped. [Key-finding profiles and correlation](https://rnhart.net/articles/key-finding/)

## Third-party effect support

The Plugins dock imports an installed Windows x64 VST3 or CLAP module into a local catalog. The worker probes module lifecycle outside the studio process. A different isolated render then processes the selected clip at the module's default settings, with a 30-second bound. It publishes owned audio only after the worker succeeds. The current host supports compatible stereo effects, with mono clips duplicated into a stereo source. The result retains the input duration.

## Measured results

- The current automated vocal-like fixture adds vibrato, a 55 ms syllable and broadband consonants. At 8, 32, 48 and 192 kHz, Hard snap reduced mean absolute pitch error on the sustained vowel from about 43 cents to under one cent. The short syllable reached its target and the unvoiced regions away from note boundaries stayed sample-identical.
- In the Windows smoke test, Hard snap moved two detuned tones from 429.00 and 339.00 Hz to 439.83 and 329.51 Hz. Editing only the first region by one semitone in OpenPitch measured 454.65 and 339.00 Hz. Each export kept its 96,000-frame duration at 48 kHz.
- The native plugin import loaded the Windows x64 VST3 and CLAP versions of the open-source DISTRHO MVerb. Both produced identical stereo samples and a mean absolute change of 0.0678494 from the dry input, with audible output after the dry fixture's last note. Both kept the input frame count.
- The Rust integration test also verified trimmed/split processed offsets, save/reopen, dry playback, undo, and cancellation without publishing a partial pitch file. The factory-chain test validates all eight chains and checks that each changes a signal.

## Acceptance limits

- Offline OpenTune and OpenPitch run on existing mono or single-line stereo clips up to two minutes. Polyphonic note separation, dedicated timing tools, pitch contour editing, and editable recall of pitch drafts remain open. Rendered audio itself survives reopening. The test signals establish pitch and timing changes. Listening validation on musical vocals remains pending.
- Live VST3/CLAP inserts and instruments, third-party plugin editors, saved plugin state and automation, PDC, automatic tail extension, and VST2 remain open. Plugin code runs under the local user's account in a separate supervised process.
- This unsigned internal ZIP includes the application, plugin worker and diagnostic. External plugin binaries are separately installed. [DPF Plugins v1.7](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7)
