# OpenLab

**Music without limits.**

OpenLab is a Windows-first, native Rust digital audio workstation in development. This Milestone 0 build is an audio check for the recording and playback foundation.

## Build on Windows x64

Install [Rustup](https://rust-lang.org/install/) and Visual Studio Build Tools with the MSVC x64 toolset and a Windows SDK. The repository pins Rust and the dependency lockfile. The prototype uses eframe with OpenGL by default. The optional Direct3D 12 build is documented with the renderer measurements.

```powershell
cargo build --release --workspace --locked
.\target\release\openlab.exe
```

Select a duration and click **Record**. OpenLab uses the Windows default input and creates a new 32-bit float WAV under `recordings/` in the working directory. **Stop** ends a recording early. **Play** auditions the saved WAV through the default output. You can also enter the path to an existing short mono or stereo WAV at the default output's sample rate.

The [development checklist](docs/milestones.md) lists what's been verified and what remains open. See the [requirements index](docs/requirements.md), [architecture](docs/architecture.md), [dependency evaluation](docs/dependencies.md), and [validation instructions](docs/m0-validation.md).
