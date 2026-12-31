<div align="center">

<img src="media/icons/png/frametane-256.png" width="128" alt="Frametane logo">

# Frametane

**A fast video editor for game clips on Windows.**

[Download for Windows](https://github.com/IndianNaked/Frametane/releases/latest) •
[Build from source](docs/BUILDING.md) •
[Motion blur](docs/MOTION_BLUR.md) •
[Architecture](ARCHITECTURE.md)

</div>

> [!NOTE]
> Frametane is an unofficial fork of
> [Venturi](https://github.com/VenturiVideo/Venturi), the video editor by Moreno
> Razzoli (Morrolinux) and its contributors, under the same
> [GPL-3.0-or-later](LICENSE) license. It is not affiliated with or endorsed by
> the Venturi project: please report problems with this version here, not there.

What it adds to Venturi:

- **Windows 10/11 x64**: scripts to set up, build and package it. See
  [Building on Windows](docs/BUILDING.md#building-on-windows).
- **Motion blur for game clips**: per clip, played live in the preview before
  any export, with presets and sharp HUDs. See [how it works and its
  limits](docs/MOTION_BLUR.md).
- **Frame rates that do not lock you in**: change a timeline's frame rate and
  resolution at any time (23.976 to 480 fps from the list, up to 1000 typed in)
  and every clip, keyframe, transition and sound stays on its second. The
  footage, the timeline, the blur and the export each have their own rate: drop
  240 fps clips on a 60 fps timeline and the blur still uses all 240.
- **Project manager**: recent projects with pictures, search, sorting and
  renaming.
- **Autosave**: unsaved work is copied aside every 30 seconds and offered back
  after a crash.

Projects are still `.vvproj` files, and those made with Venturi open as they
are. On the first start the settings, library and caches of an installed Venturi
are taken over; its own folders are left untouched.

Tested on one PC, with an AMD RX 9070 XT; NVIDIA and Intel GPUs are untested.
These additions were written with Claude Code.

Thanks to the [Venturi](https://github.com/VenturiVideo/Venturi) authors, whose
editor this is, to [Open-SVPFlow](https://github.com/Z1xus/open-svpflow), which
makes the motion blur, and to
[Interpolini](https://github.com/Z1xus/interpolini), studied as a reference.

---

*What follows is Venturi's own README: its downloads and links are those of the
original project, without these additions.*

Venturi does little, and does it well. It is an editing-focused NLE:
multi-track cutting, the transforms and tools you actually reach for while
editing, keyframes on every parameter, transitions, compound clips, ripple
delete, and the audio tools to finish the sound in place: a mixer with an
effect chain per track and voiceover recording. No node editor, no grading
suite, no node-based compositor. Editing is where the time goes, so that is
the part that has to be perfect.

**NOTE: Venturi is alpha software and is considered unstable, especially the save format. Please use at your own risk.**


## Features

- **Fast playback and scrubbing.** Timeline-wide frame cache, optional
  background proxies, playback up to 8x with pitch-preserved audio.
- **Hardware accelerated.** Decoding on NVDEC, Vulkan video or VideoToolbox,
  compositing on the GPU (Vulkan, Metal), export on NVENC, Vulkan or
  VideoToolbox, with software as the fallback.
- **Professional timeline workflow.** Track scrubbing with audio, ripple
  delete, compound clips, copy/paste properties, copy/paste of clips and
  media between projects and Venturi windows, magnet snapping, clip speed
  from 1% to 10,000%, unlimited undo with a jumpable history.
- **A key for everything.** A razor tool, ripple trims, gap closing, nudges and about 180
  other commands, each with as many keys or mouse side buttons as you like:
  search them by name or by key in Settings > Keyboard shortcuts.
- **Stream Deck keys.** Every command as a native Stream Deck action that lights
  up while it is on: see [docs/STREAM_DECK.md](docs/STREAM_DECK.md).
- **YouTube**: upload a finished export, now or on a schedule ([how to connect a channel](docs/YOUTUBE.md)).
- **A library shared by all projects.** Media and compound clips you reuse
  everywhere, and property presets (a 2x punch-in with its easing, a drop
  shadow, a voice level) applied with a drag or a shortcut, timed from the
  start or the end of any clip.
- **Audio, finished in place.** A mixer with per-track and master gain,
  balance, meters and an effect chain: 6-band equalizer and 3-band
  multiband compressor over the live spectrum, normalization (sample
  peak, true peak or EBU R128 loudness, per clip or per track, with an
  optional true-peak ceiling), lookahead true-peak limiter, loudness
  meter anywhere in the chain, mono, VST3 plugins (macOS and Linux). Whole chains are saved as presets, and
  one can be the master chain of every new timeline.
  Voiceover recorded straight onto the timeline.
- **Keyframes done right.** Every parameter is keyframable: crop, zoom,
  rotation, position, speed, opacity, audio gain. A dedicated curve editor
  with custom curves.
- **Titles, solid colours, filters, transitions.** Applied straight from the
  timeline, no node graph to wire up.
- **Motion blur.** Per clip, made from the motion in the footage and played
  live in the preview: see [docs/MOTION_BLUR.md](docs/MOTION_BLUR.md) (Windows).
- **Color correction.** Shadows, midtones, highlights and offset wheels,
  auto balance and GPU scopes (waveform, RGB parade, vectorscope,
  histogram), composed in 16-bit float.
- **Interoperability.** Timelines move in both directions through
  OpenTimelineIO, tested with DaVinci Resolve, for 10-bit grading and
  finishing.
- **Drivable by AI agents.** A built-in MCP server lets an agent such as
  Claude Code import, cut, measure audio, look at frames and export, on its
  own or in the window you are editing. See [docs/MCP.md](docs/MCP.md).
- **Linux first.** Developed and tested on Linux, not ported to it. Also runs
  on Apple Silicon Macs, and possibly Windows.

## Install

On Linux (x86_64 or aarch64), download and run the
[installer](https://github.com/VenturiVideo/Venturi/releases/latest/download/install.sh):

```sh
curl -fL https://github.com/VenturiVideo/Venturi/releases/latest/download/install.sh -o install.sh
bash install.sh
```

The downloaded installer stays pinned to that release; use
`bash install.sh latest` to install a newer release later.

The installer requires Bash, curl and tar. It installs the release's AppImage as
`~/.local/bin/venturi` and adds Venturi to your application menu, without sudo.
Pass a release tag such as `bash install.sh v0.9.0` to select a version
(releases before the installer existed are not supported). Set `INSTALL_DIR` to
choose another binary directory; desktop entries respect `XDG_DATA_HOME`.
Add the binary directory to your `PATH` to run `venturi` from the terminal.
To uninstall, run `bash install.sh --uninstall` with the same `INSTALL_DIR`
and `XDG_DATA_HOME` settings used for installation. This removes the binary,
menu entry, icons and MIME registration; your projects are preserved.

AppImages may require FUSE 2; without it, run
`venturi --appimage-extract-and-run`.

For macOS or a manual Linux installation, grab the latest build from the
[Releases](https://github.com/VenturiVideo/Venturi/releases/latest) page:

| Platform | File | Notes |
|---|---|---|
| Linux x86_64 / aarch64 | `Venturi-<arch>.AppImage` | FFmpeg bundled. Needs a Vulkan driver. |
| macOS (Apple Silicon) | `Venturi-arm64.dmg` | Ad-hoc signed, see [first launch on macOS](docs/BUILDING.md#opening-the-app-on-another-mac). |

```sh
chmod +x Venturi-x86_64.AppImage
./Venturi-x86_64.AppImage
```

To build from source, see [docs/BUILDING.md](docs/BUILDING.md).

## The name

The Venturi effect: when a fluid passes through a constriction, it doesn't
slow down, it speeds up. Tight constraints make Venturi faster, so your edits
stay fluid even on modest hardware.

## Contributing

Issues and pull requests are welcome. For questions, feedback and feature
ideas, open an [issue](https://github.com/IndianNaked/Frametane/issues). Before
opening a PR:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test --workspace
```

The `CI` workflow runs the same three steps on every pull request. Unit tests
live in `crates/<crate>/src/tests/`, not inline, see
[Where unit tests live](docs/BUILDING.md#where-unit-tests-live). The full
conventions (for humans and coding agents alike) are in [CLAUDE.md](CLAUDE.md)
and [AGENTS.md](AGENTS.md); the design is in [ARCHITECTURE.md](ARCHITECTURE.md).

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).

DaVinci Resolve is a trademark of Blackmagic Design Pty Ltd. Venturi is an
independent project, not affiliated with or endorsed by Blackmagic Design.
