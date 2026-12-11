# Arrangement layout

The Windows studio uses the supplied screenshots as a workflow reference. OpenLab's dark, cool palette, original mark, typography and accent colors distinguish the finished interface.

![Empty project in the new arrangement](images/arrangement-empty.png)

The transport and clock sit above a full-width arrangement. The track column stays fixed horizontally while clips scroll. Track gain, pan, mute, solo and FX are available beside their lanes. The ruler can show 4/4 bars or elapsed time. Changing the grid BPM changes ruler spacing and the MIDI editor grid. It leaves existing sample-frame positions intact. The drop target accepts WAV and Standard MIDI files.

Select a track header and use Ctrl+C and Ctrl+V to paste a copy below the selected track in the current project. The copy retains timing, track settings, effects and source media. Drag track names to reorder rows, or use the **Track** menu. Project undo covers pasting and reordering.

Right-click a track header and choose **Duplicate track** to copy the track beneath itself while keeping the current clipboard. Select an audio clip and use Ctrl+C, then select an unfrozen audio track and use Ctrl+V to paste at the playhead. Right-click **Copy clip** and **Paste clip here** place a copy at the clicked time in the destination lane. The clipboard shares media within the open project. Pasted clips retain their trims, fades and rendered audio, and each becomes an independent clip with its own undo step.

Select an audio clip, open **Clip controls**, and enable **Paint repeats**. Right-drag along the same lane. OpenLab previews consecutive copies at the clip’s exact edited length. Repeats keep trims, fades and rendered pitch edits. A stroke skips an identical repeat and stops at other audio. One stroke creates one undo step.

The lower strip opens the FX rack, vocal tools, plugin browser and clip inspector. It also switches between Arrangement, Mix console and Songbook. Mastering is nearby in the transport row.

![OpenTune in the full-width vocal panel](images/arrangement-opentune.png)

The OpenTune dial and note keyboard control the existing pitch render. The root note is available in major and minor scales. The same vocal panel contains OpenPitch and access to the preserved original take. [Vocal processing and plugin capabilities](vocal-workbench-validation.md)
