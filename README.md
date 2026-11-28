# OpenLab

**Music without limits.**

OpenLab is a Windows-first, native Rust digital audio workstation in development. The Milestone 1 studio can record or import WAV clips, arrange them on a timeline, save and recover a portable project, and export a stereo WAV.

## Build on Windows x64

Install [Rustup](https://rust-lang.org/install/) and Visual Studio Build Tools with the MSVC x64 toolset and a Windows SDK. The repository pins Rust and the dependency lockfile. The prototype uses eframe with OpenGL by default. The optional Direct3D 12 build is documented with the renderer measurements.

```powershell
cargo build --release --workspace --locked
.\target\release\openlab.exe
```

## First project

1. Click **New project** and choose a name and location. OpenLab creates a folder with a `.openlab` extension. To reopen it, choose `Project.openlab` inside that folder.
2. Click **Record**, then **Stop** to keep the take. **Import WAV** copies a mono or stereo WAV into a new track. Click the time ruler to set the playhead.
3. Drag clips to position them. Select a track to adjust its gain and use **Mute** to silence it. **Play** auditions the arrangement from the playhead. **Rewind** jumps to the beginning.
4. Click **Save** or press **Ctrl+S**. **Export WAV** creates a new stereo float32 WAV from frame zero through the end of the arrangement.

This build uses the Windows default audio devices. The project starts at the default output rate, with a 48 kHz fallback for offline work. WAVs and active devices must use the project rate. OpenLab flags a rate mismatch before adding a clip. After an interrupted session, the app can open a newer autosave for review and offer a **Recover take** button for readable recordings outside the manifest.

Run `openlab.exe --audio-check` to open the original standalone device diagnostic.

The [development checklist](docs/milestones.md) lists what's been verified and what remains open. See the [requirements index](docs/requirements.md), [architecture](docs/architecture.md), [dependency evaluation](docs/dependencies.md), and [studio validation report](docs/m1-validation.md).
