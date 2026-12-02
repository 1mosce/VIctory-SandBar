# VIctory-SandBar

VIctory-SandBar runs an Xbox Series title's own executable natively on Windows,
with its graphics translated to Direct3D 12. It continues the
[VIctory](https://github.com/Marvisak/VIctory) line of work (DLSS, frame
generation, the F1 menu), and its own focus is the memory model: the title's
memory placed in the card's memory over resizable BAR ("ReBar"), instead of
copied there every frame.

![Before and after: where the title's memory lives and what is copied](docs/images/memory-model.png)

> [!IMPORTANT]
> **Requires Windows 11 version 24H2 or newer, a GeForce RTX 30 series or newer
> card, and resizable BAR enabled.**
>
> SandBar's memory model puts the title's memory in the card's memory through
> resizable BAR ("ReBar"), using Direct3D 12 GPU upload heaps. Microsoft's runtime
> offers them only on Windows 11 24H2 (build 26100) and newer, and only when the
> **whole** of the card's memory is visible through ReBar. Windows 10 and Windows 11
> 23H2 or older never offer them, even with ReBar on. **GeForce RTX 20 and GTX 16
> cards have no ReBar support from NVIDIA**, so they cannot use it at all.
>
> - Check your Windows version with `winver`: it must say 24H2 or newer.
> - Update your graphics driver (NVIDIA 531.41 or newer is needed; use the latest).
> - In the motherboard BIOS: boot in UEFI mode with **CSM off**, and turn on **Above 4G
>   Decoding** and **Re-Size BAR Support**. An old motherboard BIOS may need an update
>   to show these options.
> - Check that the NVIDIA Control Panel's Help > System Information shows
>   **Resizable BAR: Yes** (or GPU-Z shows Resizable BAR: Enabled).
> - Still "No" on an **RTX 3060 Ti, 3070, 3080 or 3090**? Many of these cards, made
>   before spring 2021, need a graphics card firmware (VBIOS) update before ReBar
>   works: NVIDIA's
>   [Resizable BAR Firmware Update Tool](https://nvidia.custhelp.com/app/answers/detail/a_id/5165)
>   for Founders Edition cards, or your card maker's support page for its model
>   (ASUS, MSI, Gigabyte, Zotac, EVGA, Palit, Gainward, Galax/KFA2, Inno3D...). Never
>   flash firmware meant for another card. Laptops: ReBar depends on the laptop
>   maker's BIOS updates.
> - Without all of this, the game still runs, without the card pools and a little
>   slower, and says so in a message box at start.

> **No game files, code or assets are included.** You need your own legally
> obtained copy of the title. Not affiliated with or endorsed by the title's
> developer or publisher, nor by NVIDIA. See
> [docs/asset-policy.md](docs/asset-policy.md).

## Download

**[Latest release](https://github.com/SandBar-developer/VIctory-SandBar/releases)**:
a zip with `victory.exe` and the rig launcher `Play-MyRig.cmd`. No game files.

## Quick start

1. Put the zip's contents next to `game_scarlett_master.exe` in **your own
   dump** of the title's Xbox Series build v1.0.2.1.
2. Double-click `victory.exe` (or `Play-MyRig.cmd`, which checks the PC first
   and picks settings: [docs/rig-launcher.md](docs/rig-launcher.md)). Windows
   may say the publisher is unknown: "More info", then "Run anyway".
3. The first start asks once to download NVIDIA's DLSS files (about 70 MB), and
   builds every shader before the first frame. This takes a while, once per
   version.
4. Press **F1** in the game for settings, **F3** for the stats panel. Every
   setting: [docs/settings.md](docs/settings.md).
5. If the memory model misbehaves, turn its parts off one at a time with a line
   such as `VICTORY_POOL_MIRROR=0` in
   `%LOCALAPPDATA%\victory\victory-settings.txt`
   ([how](docs/memory.md#defaults-and-turning-one-off)).

## Requirements

- **Windows 11 24H2 or newer, an RTX 30 series or newer card, and resizable BAR
  on** for the memory model (see the note at the top). Windows 10, older
  Windows 11 and RTX 20 / GTX 16 cards run without it.
- A CPU with AVX2, 32 GB of RAM or more, an SSD.
- An NVIDIA GeForce RTX card (RTX 20 or later: shader model 6.6 and mesh
  shaders) with a recent driver. GTX 10 and 16 cards do not work.
- Frame generation: DLSS on RTX 40 and 50, FSR 3 (2x) on RTX 20 and 30
  ([docs/dlss.md](docs/dlss.md#frame-generation-what-your-card-supports)).
- The Series X profile fills a 10 GB card; on 8 GB, use Series S.
- Windows 10: the first start offers Microsoft's newer Direct3D 12 runtime
  (about 22 MB), which the shaders need.

## Results

One PC: RTX 3080 10 GB with resizable BAR, Ryzen 9 7900X3D.

| Profile | Before this work | Now |
|---|---|---|
| Series S, 1280x720, no DLSS, standing still | 21.7-22.7 fps, 1% low about 10 | **28.9 fps** (0.2.0: 26.0) |
| Series X, DLSS Performance to 2560x1440 | | about **21 fps** |

It also uses less memory: about 7.1 GB of video memory and 18.5 GB of RAM in
that scene. A frame takes as long as the slower of the CPU and the card; here
the card is about 84% busy. Please report
your card and frame rate. Details: [docs/memory.md](docs/memory.md#measured-results).

## Known issues

- Some faces may still load gray at times (likely video memory on a 10 GB card).
  Faces that stayed frozen in their rest pose (#8, #9, #11) move again since 0.3.0.
- Smeared reflections, and indoor reflections that show only the sky for a moment
  after the view changes, are being looked into.
- Resizable BAR placement is new and tested on one card. If it fails, the game
  goes on without it and a message box says why: Ctrl+C copies the text, Yes
  opens the report form.
- `victory.exe` is not signed, so Windows and some antivirus programs warn.
  Windows Defender has flagged it for some players. That is a false positive
  from what an emulation layer has to do: it loads another program's code into
  its own process, patches a few of its instructions, hooks its imports and
  memory writes, makes memory executable, and is linked with lower address
  randomisation (`/HIGHENTROPYVA:NO`, so the card's memory can be mapped where
  the game expects it). New, unsigned files from a small project also have no
  reputation yet. Check the zip's SHA-256 against the release page, or build it
  yourself from source (below); if Defender quarantines it, you can restore it
  and add an exclusion for its folder, or report the false positive to Microsoft
  at <https://www.microsoft.com/wdsi/filesubmission>.
- No ray tracing by default; the first run of a new build stutters until
  shaders are built. More in
  [docs/troubleshooting.md](docs/troubleshooting.md#known-problems).

## Building from source

Needs [Rust](https://rustup.rs) and the Visual Studio Build Tools with
"Desktop development with C++".

```powershell
git clone https://github.com/SandBar-developer/VIctory-SandBar
cd VIctory-SandBar
cargo build --release --locked -p victory
.\target\release\victory.exe play 'D:\Games\MyDump\game_scarlett_master.exe'
```

The script launcher, its options, Steam and data folders:
[docs/launcher.md](docs/launcher.md).

## Reporting issues

Search, then report at
[the issues page](https://github.com/SandBar-developer/VIctory-SandBar/issues).
Attach both logs (the play log in `%LOCALAPPDATA%\victory\logs\` and
`crashes.log`), your GPU, Windows version and release; see
[docs/troubleshooting.md](docs/troubleshooting.md#before-you-report-a-problem).

## Docs

- [docs/settings.md](docs/settings.md): the F1 menu, controls, pads.
- [docs/launcher.md](docs/launcher.md): first start, Steam, building, script launcher options.
- [docs/rig-launcher.md](docs/rig-launcher.md): `Play-MyRig.cmd`.
- [docs/memory.md](docs/memory.md): the memory model, measurements, switches.
- [docs/dlss.md](docs/dlss.md): DLSS, frame generation, MFG Unlocker.
- [docs/troubleshooting.md](docs/troubleshooting.md): common errors.
- [docs/windows-memory.md](docs/windows-memory.md): RAM and VRAM limits on Windows.
- [docs/crash-addresses.md](docs/crash-addresses.md): known crash addresses.
- [docs/architecture.md](docs/architecture.md), [docs/findings.md](docs/findings.md),
  [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md),
  [docs/unified-memory-classes.md](docs/unified-memory-classes.md),
  [docs/linux-proton.md](docs/linux-proton.md) (experimental).

## Credits

A tree of other people's work with a little on top; the history is kept.

- **trustno1-coder**, who maintains the
  [NVIDIA fork](https://codeberg.org/TrustNo1-Coder/VIctory-NVIDIA) this project continues,
  and everyone who sent it pull requests: everything above the memory model.
- **[foxhound](https://github.com/readmet3xt-lab/foxhound)** by
  readmet3xt-lab: the base of that work since 2026-11-26, and through it:
- **[VIctory](https://github.com/Marvisak/VIctory)** by Marvisak and its
  contributors: the loader, the runtime services, the Direct3D 12 back end and
  the shader recompiler.
- **[fxceless/victory-fork](https://github.com/fxceless/victory-fork)**,
  **[avatarmanz/VIctory-7900XTX](https://github.com/avatarmanz/VIctory-7900XTX)**,
  **[codec-d/cool_fox](https://github.com/codec-d/cool_fox)**,
  **[DexNom/VIctory](https://github.com/DexNom/VIctory)**,
  Leonida, Kelvaroq's fork, Neptune, xcl, and the others foxhound's README
  names.
- **[Belobug/VIctory-Belobug-AMD](https://github.com/Belobug/VIctory-Belobug-AMD)**:
  ported here by hand, among them the descriptor-heap record switches
  (`VICTORY_SYNC_FINE`, `VICTORY_SPANS_QUICK`, `VICTORY_HEAP_SYNC_AT_SUBMIT`),
  the frame-rate switch and the texture-queue work; the commits name the
  Belobug commits they came from.
- **[lobomfz/VIctory-xmem](https://github.com/lobomfz/VIctory-xmem)**: sharing
  the title's memory between CPU and GPU by residency instead of by copies,
  done there with a driver patch on Linux/RADV, was the inspiration for this
  fork's memory model. No code of it is used here.
- Testing save sharing (F1 > EXPORT SAVE / IMPORT SAVE) with their own saves:
  [DueTonight](https://github.com/DueTonight) and
  [mikan123pro](https://github.com/mikan123pro).
- NVIDIA Streamline, DLSS and Reflex are NVIDIA's; they are loaded at run time
  from a folder you supply.
- Much of this fork's code was written with
  [Claude Code](https://claude.com/claude-code).

What it carries from earlier forks, in detail:
[docs/findings.md](docs/findings.md#what-victory-sandbar-carries-from-earlier-victory-forks).

## License

GPL-3.0-or-later, as VIctory and foxhound. See
[LICENSE](LICENSE); the one file that is not covered is named in
[docs/asset-policy.md](docs/asset-policy.md). NVIDIA's, AMD's and Microsoft's
files are downloaded at run time from their own sources, under their own
licences, and are not part of this repository or its releases.
