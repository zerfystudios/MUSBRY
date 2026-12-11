# Arrangement layout

The Windows studio uses the supplied screenshots as a workflow reference. OpenLab's dark, cool palette, original mark, typography and accent colors distinguish the finished interface.

![Empty project in the new arrangement](images/arrangement-empty.png)

The transport and clock sit above a full-width arrangement. The track column stays fixed horizontally while clips scroll. Track gain, pan, mute, solo and FX are available beside their lanes. The ruler can show 4/4 bars or elapsed time. Changing the grid BPM changes ruler spacing and the MIDI editor grid. It leaves existing sample-frame positions intact. The drop target accepts WAV and Standard MIDI files.

Select a track header and use Ctrl+C and Ctrl+V to paste a copy below the selected track in the current project. The copy retains timing, track settings, effects and source media. Drag track names to reorder rows, or use the **Track** menu. Project undo covers pasting and reordering.

Right-click a track header and choose **Duplicate track** to copy the track beneath itself while keeping the current clipboard.

Double-click a track name or use **Rename track** from its context menu. **F2** opens the same editor for the selected track. Enter commits the name and Escape cancels it. Names are saved in the project and can be undone.

Ctrl-click audio clips to add them to or remove them from the selection. Drag any selected clip to move the group while retaining the time and track offsets. Each destination lane needs an unfrozen audio track. The group stops together at the start of the timeline. Delete removes the current clip selection. Delete on a track header removes the selected track.

Use Ctrl+C to copy the selected clips and Ctrl+V to paste at the playhead. Keep the group selected to paste onto the same lanes, or select an unfrozen audio track to paste starting in that lane. The clip and lane context menus paste at the clicked time. The earliest clip starts at the paste point, and the topmost copied lane maps to the destination track. Pasted clips share media within the open project and retain their trims, fades and rendered audio. Each move, paste or deletion of a group takes one undo step.

Select an audio clip, open **Clip controls**, and enable **Paint repeats**. Right-drag along the same lane. OpenLab previews consecutive copies at the clip’s exact edited length. Repeats keep trims, fades and rendered pitch edits. A stroke skips an identical repeat and stops at other audio. One stroke creates one undo step.

The lower strip opens the FX rack, vocal tools, plugin browser and clip inspector. It also switches between Arrangement, Mix console and Songbook. Mastering is nearby in the transport row.

![OpenTune in the full-width vocal panel](images/arrangement-opentune.png)

The OpenTune dial and note keyboard control the existing pitch render. The root note is available in major and minor scales. The same vocal panel contains OpenPitch and access to the preserved original take. [Vocal processing and plugin capabilities](vocal-workbench-validation.md)
