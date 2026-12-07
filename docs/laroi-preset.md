# Laroi Preset

Select an audio track, open **FX rack**, then choose **Factory chains → Laroi Preset**. The rack follows the order in the supplied Top 3 screenshot. Its name is saved with the project. **Save rack preset** exports the chain for use in other projects. Use **Rename rack** to label a modified chain.

The FX build is required for the portable preset. If OpenLab reports `unknown variant 'vocal'`, save and close that session and relaunch the updated FX build. The same preset file can then load through **Load rack preset**, and the factory copy is available inside the rack.

![All seven native effects in the Laroi rack](images/laroi-fx-rack.png)

| BandLab reference | OpenLab processor | Starting settings |
| --- | --- | --- |
| DIGI Comp | Digital Compressor | 22 ms attack, 90 ms release, −19 dBFS threshold, 3.1:1 ratio, 6 dB knee. Estimated from the picture. |
| Noise Gate | Noise Gate | −30.2 dBFS threshold, 5 ms attack, 200 ms release. Read from the screenshot. |
| DeEsser | De-Esser | −20.4 dBFS threshold and 13,982 Hz detector frequency. Read from the screenshot. |
| EQ3-M | Three-Band EQ | −2.5 dB low shelf, 0 dB mid, +3 dB high shelf, 1,030 Hz mid sweep. Estimated from the picture. |
| D-Delay | Filtered Delay | 225 ms, 20% feedback, 310 Hz low cut and 5,400 Hz high cut, 100% dry, 15% wet and 0 dB output. Estimated from the picture. |
| Graphic EQ | Graphic EQ | Seven bands from 100 Hz to 6.4 kHz, initially flat, with 0 dB output. Estimated from the picture. |
| Studio Reverb | Room Reverb | 12% mix, 12% size and 10% tone. Read from the screenshot. |

OpenLab implements its own processors. The compressor uses a soft knee, the gate uses hysteresis, and the de-esser uses a high-pass detector with broadband gain reduction during sibilants. The EQs use RBJ filters. The delay filters its feedback, and the room uses damped feedback combs and all-pass diffusion. Percentage and frequency controls have the native OpenLab responses. The de-esser detector is capped below Nyquist at lower project sample rates. [Audio EQ Cookbook](https://www.w3.org/TR/audio-eq-cookbook/) · [Schroeder reverberators](https://www.dsprelated.com/freebooks/pasp/Schroeder_Reverberators.html)

Rack cards show their actual parameters. Adjust a dial or its numeric readout, bypass individual effects, and use **Options** to reorder or remove a processor. Stop transport to edit the chain.

## midwxst

Choose **FX rack → Factory chains → midwxst**. The second reference shows the same processor order, gate and de-esser settings, and dial positions. The shared stages use the settings in the table. **midwxst** sets Room Reverb to 31% mix, 21% size and 10% tone, as shown in its reference. The unnumbered dials use the estimates above.

## Validation

The Windows studio applied all seven effects, checked bypass and undo, saved the rack, exported and loaded its portable preset, and printed a same-rate stereo mix. At 48 kHz the fixture's dry export was 2.000 seconds. The processed export was 6.294 seconds with effect tails. Across the shared time range the mean absolute sample difference was 0.1398. The processed peak after the fixture's input signal stopped was 0.0327, while the original in that interval was silent.

The Windows studio also loaded **midwxst** from the factory menu, saved the project, exported and reloaded the portable preset, and rendered 6.717 seconds from the 2.000-second dry fixture at 48 kHz.

Automated checks measure below-threshold gate reduction, high-frequency de-essing, compressor response, EQ response, delayed repeats, reverb decay and stereo behavior. The full chain remains finite at 8, 44.1, 48 and 192 kHz and the preset round-trips all seven processors and their settings.
