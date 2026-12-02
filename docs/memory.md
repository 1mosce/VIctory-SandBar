# Memory: one console memory on a PC with two

This page explains how VIctory-SandBar places the title's memory on a PC with
an NVIDIA card, why, and what it measured. It is written for players who want
to know what the defaults do and for contributors who want to compare or port
the work.

![Before and after: where the title's memory lives and what is copied](images/memory-model.png)

Every switch named here is a `VICTORY_*` environment variable read by the
layer. The code and its commit messages are the authority; the module docs
named in each section give the details and the evidence.

## The problem

The console has **one memory** that its CPU and GPU share. The title writes a
buffer with the CPU and the GPU reads the same bytes at the same address; the
GPU writes a result and the CPU reads it back from the same place. Nothing is
copied.

On a PC the title's memory is system RAM, and the card's memory (VRAM) is on
the other side of PCIe. To make the title's GPU work run, the layer has
historically kept a **shadow**:

- **Host copies** of title memory on the card (or in memory the card can
  read), one per buffer, view or texture the title uses.
- **Refreshes** before each submission, so the copies show what the title's CPU
  wrote. To find what changed, the layer used Windows' **write watch**,
  **guards** (pages made read-only, so that a write faults and is noted, then
  opened again) and **compares** of copies against title memory.
- **Copy-backs**: what shaders wrote is snapshotted, compared and **landed**
  back into title memory, so the title's CPU can read it.

That is correct, but it costs:

- CPU time on the layer's submitting thread, which prepares every submission;
- waits on the title's own threads (guard faults, the guards' lock, the wait at
  the title's list close);
- VRAM for the copies;
- PCIe traffic both ways.

The fork assumes the console's rule, which it measured on this title (RTX
3080, Series S profile, 2026-12-01; `crates/victory-gpu/src/memory_model.rs`):

- the title writes what a submission reads **before** it submits it (of what
  submissions read, about 98% is not written between the send and the title
  being told; the rest is rings and streaming);
- the title reads what the GPU wrote **only after** that work's fence;
- the title reads back very little of what the card writes (about one landed
  page in 490 a frame).

With that rule, most regions of title memory do not need to be watched or
compared at all: what changed can be found once per submission, or is told by
whoever wrote it.

## What the fork does, region by region

### Card pools: the title's stores are the upload

`VICTORY_CARD_POOLS=185:38:47` (`crates/victory-gpu/src/cardpool.rs`, with
`crates/victory-hle/src/modules/xmem.rs` and `crates/victory-gpu/src/shadow.rs`).

The title makes all its GPU memory while it loads. One reservation of
**185 MiB** holds the 174 MiB buffer its instance-culling programs, constant
ring and indirect arguments live in. The title splits it at fixed offsets
into parts with different memory kinds. Card pools split it the same way:

- the **38 MiB lead** stays in PC memory. It holds the title's descriptor
  heap, which the layer reads at every draw while recording lists. A CPU load
  from card memory costs about 540 ns against about 0.2 ns from PC memory;
  with the heap on the card the game ran at 4 fps.
- the next **47 MiB**, write-combined memory the title's CPU writes and does
  not read, is a D3D12 **GPU upload heap** (`D3D12_HEAP_TYPE_GPU_UPLOAD`):
  card memory mapped for the CPU through the **resizable BAR**. The heap is
  placed at the title's own address, so the title's CPU stores go straight
  into VRAM. **Its stores are the upload**: no copy, no write watch, no guard,
  no compare.
- the **100 MiB back**, cached memory, stays in PC memory; its copy for the
  GPU is in a second heap of card memory.

The driver gives each heap its address range when it is made, from the bottom
up; the layer makes the heap and reserves the PC parts right before and behind
it. This only works with high-entropy address randomisation off: `victory.exe`
is linked with `/HIGHENTROPYVA:NO` (`apps/victory/build.rs`). With it on, the
driver's ranges lie above 2^40, outside the title's window, and card pools are
not made (the log says so).

Card pools need a resizable BAR, a recent Windows 11 (24H2 or newer; Windows
10 has no GPU upload heaps, resizable BAR on or not) and a driver that offers
them. When the device says it offers none (`D3D12_OPTIONS16`), the log says
`card pools: the device offers no GPU upload heaps`, a message box says what
they need (with no report form: `VICTORY_CARD_POOLS=0` stops it), and the
reservation is made as before. When the heap's creation fails anyway, the log
says `card pools: no heap in the card's memory mapped for the CPU`.

This is the idea the fork is named after: a stretch of memory between CPU and
GPU that both reach directly.

### Card fills

`VICTORY_CARD_FILLS=1` (`crates/victory-gpu/src/host/card_fills.rs`).

Constant buffer views that read out of the card pools are copied by the card
into a ring of the list's, not read by the CPU: about 3,500 such fills a frame
read by the CPU from the card part cost 37 ms.

### Heap hooks: the descriptor heap is never read back

`VICTORY_HEAP_HOOKS=1` (`crates/victory-gpu/src/heap_hooks.rs`; the sites
are found at load by `victory_loader::heap_sites`).

Every store the title makes into its descriptor heap is hooked when the title
is loaded, and so are its `memcpy`, `memmove` and `memset` and the layer's own
record writes. A hooked write notes which **32-byte descriptor records** it
wrote. The heap's sync reads and makes only those records; it never reads the
heap back to find what changed. With the heap in the card pools' lead, reading
it whole cost **35 ms a frame**; with the hooks, **1.3 ms**.

The hooks also tell the write watch the **4 KiB parts** they wrote instead of
whole 64 KiB blocks (`VICTORY_HEAP_HOOKS_PARTS`, on with the hooks;
`=0` goes back to blocks): copies over the heap took 8.5 MB a frame for 1.6 MB
changed before that.

The heap's own addresses stay guarded: a write no hook took is caught there
and traced (`heap-writers.tsv`).

### Pool mirror: the 1277 MiB pool in reserved card buffers

`VICTORY_POOL_MIRROR=1277` (`crates/victory-gpu/src/arena/mirror.rs`,
`crates/victory-gpu/src/host/arena_uploads.rs`).

The title's **1277 MiB write-combined GPU pool** cannot simply be placed in
card memory like the card pools: the title's CPU reads it a lot, and with it
in the card's memory the title's streaming thread ran about six times longer.
So the pool stays in PC memory, and a mirror of it lives on the card:

- one **reserved buffer** per 1 GiB window; its 64 KiB **tiles get memory
  when first used** (a buffer, view or texture over them is made). Buffers and
  views over the pool are copies placed over the mirror.
- **CPU writes** are found by **one write-watch sweep per submission**, plus
  the writers' notices, and sent up in **one batched copy list** that runs
  before the submission's own lists.
- **Textures over the pool are detiled from the mirror**
  (`VICTORY_POOL_MIRROR_TEXTURES=1`, a `victory play` default since commit
  `8ddd9939`), so they see what shaders wrote there. Each submission that
  declares shader writes over the pool raises the notice count of those
  ranges when it is prepared, so the refreshes of later submissions, which run
  behind its writes on the queue, detile those textures again.
- **Nothing of the pool is copied back** to title memory
  (`VICTORY_POOL_BACK=0`, a `victory play` default since `8ddd9939`): no
  before-copies kept on the card, no compare pass, no landing. Title memory
  keeps its own bytes where shaders wrote the mirror, so the title's CPU writes
  found by the sweep are not sent over any range shaders were declared to
  write.

With `VICTORY_POOL_BACK=1` (the layer's own default) shader writes go back by
a **compare on the card**: the ranges a submission declares are copied on the
card before its lists, and a compute pass after them packs only the
**256-byte blocks that differ**, each with a mask of the dwords that differ,
into memory the CPU reads. The **relay thread lands** those dwords into title
memory **before the title's fence** is signalled, and landing tells the
texture readers. That copy-back is recorded off the hot path (its time on the
submitting thread went from 6.4-10.7 ms to 1.3-1.5 ms a frame), but its kept
buffers cost VRAM: leaving it out uses about 700 MB less video memory.

Without the copy-back, faces stay frozen in their rest pose (issues #8, #9,
#11): shaders are declared to write ~2.7 GB a frame over the pool in coarse
ranges, and the title's CPU writes inside them (per-frame inputs, it seems)
never reach the mirror. `VICTORY_POOL_COHERENT=1` (on in `victory play` with
`_DIFF=1` and `_NARROW=1` since 2026-12-02, off in the layer; only with
`VICTORY_POOL_BACK=0`) keeps a **coherent set**: a 64 KiB block joins when the
sweep finds the title's CPU wrote it over declared shader writes. Inside the
set the pool behaves as with `VICTORY_POOL_BACK=1` (CPU writes sent around the
flights in the air, shader writes copied back and landed); outside it nothing
changes. The set only grows, up to `VICTORY_POOL_COHERENT_MAX_MB` (256 by
default). `VICTORY_POOL_COHERENT_PULL=1` merges a joining block's earlier
shader writes into title memory before it is synced;
`VICTORY_POOL_COHERENT_JOIN_WAIT=1` makes a join wait for the flights in the
air over its block. The log line `pool coherent set (VICTORY_POOL_COHERENT)`
gives its size, joins, the CPU bytes it sends that were dropped before, and the
landing time.

The set's copy-back is what it costs (Series S spin bench, RTX 3080: 22.2 to
20.1 fps, ~220 MB of declared shader writes copied back a frame, 5-13 ms of
landing, +440 MB of video memory). Its other modes, all off by default:

- `VICTORY_POOL_COHERENT_DIFF=1`: nothing is copied back. Each time the sweep
  finds a block of the set written, it compares the block with a copy kept in
  the PC's memory (as many bytes as the set) and sends only the dwords the
  title's CPU changed, joined over gaps of up to 256 bytes where no shader
  writes. What shaders wrote in the mirror stays wherever the CPU did not
  write, so title memory being older there does no harm. A block is sent whole
  once when it joins, as before. If the title's CPU reads what shaders wrote
  there, it reads old bytes.
- `VICTORY_POOL_COHERENT_BACK=0`: nothing is copied back, and the set's blocks
  are sent whole as with the copy-back. A send then carries title memory's old
  bytes over what shaders wrote in the block.
- `VICTORY_POOL_COHERENT_NARROW=1`: a block joins only once the title's CPU is
  seen changing a dword that shaders were declared to write. It is compared
  with a copy taken at its first write. With the compare, a block that joins
  this way is never sent whole.
- `VICTORY_POOL_COHERENT_QUIET_S=N`: a block the title's CPU has not written
  for N seconds leaves the set.

The line names the mode and gives, a frame, the CPU bytes sent in the set,
the compare's time and reads, the bytes copied back and the landing time.

### Arena upload-on-write: the 16 GiB arena refreshed by notices

`VICTORY_ARENA_UPLOAD=1` (`crates/victory-gpu/src/arena.rs`).

The title reserves one **16 GiB GPU arena** and maps physical pages into it.
No CPU writes there (it took no guard fault at all); what changes it is told
by its writers: DirectStorage, file reads, page remaps, Bink video frames and
the layer's own copies. With this switch the arena is taken out of the guards
and the write watch, and its copies are refreshed only from those notices,
exactly the bytes written. Before, 64 KiB guard blocks made refreshes copy
14-19 MB a frame for 3-4.5 MB changed. A page of the arena that is also
mapped at another address is watched there.

`VICTORY_ARENA_UPLOAD_CHECK=1` (off) compares a sample of the copies with
title memory every 5 s, to find a writer that tells nothing.

### Land in place: no landing for memory the title reads back

`VICTORY_LAND_IN_PLACE=2` (`crates/victory-gpu/src/inplace.rs`).

Cached GPU-writable memory the title reads back is opened as a host heap over
the title's own pages (`OpenExistingHeapFromAddress1`, `ID3D12Device13`), so
the GPU writes it in place over PCIe and there is nothing to land. That saved
about 6 ms a frame behind each present. `1` covers private memory; `2` adds
page-pool views.

### No guards, and the heap pass at submit

`VICTORY_NO_GUARDS=1` (`crates/victory-gpu/src/watch.rs`) and
`VICTORY_COMING_AT_SUBMIT=1` (`crates/victory-gpu/src/host.rs`).

Guards are kept only on the descriptor heaps and on the card pools'
reservation (whose PC parts only the guards keep up to date). Everywhere else
a write is known only when its writer tells it or the per-submission sweep
finds it, which is the console's rule. The title's threads no longer wait on
guard faults or the guards' lock.

The descriptor heap pass is waited for at submission instead of at the title's
list close.

Do **not** combine `VICTORY_COMING_AT_SUBMIT` with `VICTORY_SUBMIT_SPLIT`:
together they glitched.

### Finer copies of loose memory, and vertex streams up to the next texture

`VICTORY_WINDOW_KB=256`, `VICTORY_WINDOW_TAILS=1` and `VICTORY_STREAM_BOUND=1`
(`crates/victory-gpu/src/shadow.rs`; defaults of `victory play` since 0.2.x).

Title memory the card reads outside any buffer object gets a copy of the
window around it. The windows were 4 MiB cells, and an ask without a length
(a root view) took its cell and 2 MiB beyond: **6 MB** each. In the 16 GiB
arena nearly all of those came from mesh programs reading their vertex
streams through root views (354 mesh programs, 8,107 stream addresses in one
run), and the title streams a model's vertices in beside its textures. So
each small stream held a 6 MB window over textures: 2.9 GB of windows for
what lay within about 0.7 GB.

Now a window starts at the first address read and is cut on a 256 KiB grid,
and a vertex stream reaches to the next texture in use (a live index of the
title's textures, made when one is first used and dropped when the title
releases it), at least 64 KiB and never past the old 6 MB.

Measured (RTX 3080, Series S, plain `victory play` starts with the other
defaults on, four runs):

- **24.7-25.6 fps** against 22.7-23.9;
- **about 1 GB less video memory** (8.5-8.7 GB against 9.0-9.7 GB);
- the arena's copy refreshes **15.7 ms** a frame (all threads) against 23-25;
- with the camera turning (`VICTORY_SPIN=1`, a bench switch that holds the
  right stick from 10 s after the world appears): 16.3 fps against 15.3, the
  arena's refreshes 32 ms against 60;
- meshes as before (frames captured and compared).

### Submit frames: the title may present a frame ahead

`VICTORY_SUBMIT_FRAMES=2` and `VICTORY_SUBMIT_DEPTH=128`
(`crates/victory-gpu/src/queue/behind.rs`; defaults of `victory play` since
commit `401d7eaf`).

The layer's submitting thread works through a line of the title's
submissions. With the layer's own default (`VICTORY_SUBMIT_FRAMES=1`), the
title's present waited until at most one present was in that line, so the
title could not fill a frame while the layer prepared the one before and the
card rendered the one before that: **11.8 ms a frame** of waiting at presents.

Under the console's rule the title keeps what a submission reads until its
own fence says the card is done, and the layer's preparing always runs
before the card reads. So the title may run one frame further ahead, paced
by its own fences, with room in the line for it (`VICTORY_SUBMIT_DEPTH=128`:
two frames' submissions are about 88; the layer's own default is 64).

Measured (RTX 3080, Series S, a plain `victory play` start with the other
defaults on):

- the title's wait at presents: **11.8 ms → 0** a frame;
- the card's idle time between submissions: **18.3 ms → 8.1 ms** a frame;
- the image held;
- the frame rate unchanged within noise.

What each present waits on now is mostly the title's own threads (about
28 ms of a ~35 ms frame in a timeline), not the layer's.

### The process-memory walk is off

`VICTORY_PROCESS_MEMORY=1` asks for it (`crates/victory-gpu/src/procmem.rs`).

The `process memory:` log line walked the whole address space with
`VirtualQuery` every five seconds. With the title's ~38,000 views and 50 GB
committed, a walk outlasted the five seconds, so its thread took a core all
the time. It is now off unless asked for, as the other diagnostics are.

## Where each region lives

| Title memory | Size | Where it lives with the fork's defaults | How the card sees CPU writes | How the CPU sees GPU writes |
|---|---|---|---|---|
| Card pools: lead (descriptor heap) | 38 MiB | PC memory, with a copy for the GPU | heap hooks tell the records written; guards on the heap | as before (compare and landing) |
| Card pools: write-combined part | 47 MiB | **card memory, mapped for the CPU through the BAR** | the title's stores are already there | (title does not read it) |
| Card pools: cached back | 100 MiB | PC memory, with a copy in card memory | guards and refresh, as before | as before (compare and landing) |
| Write-combined GPU pool | 1277 MiB | PC memory, **mirrored** in reserved card buffers; textures over it detiled from the mirror | one write-watch sweep and batched upload per submission | not copied back (`VICTORY_POOL_BACK=0`); the GPU's own readers see the mirror |
| GPU arena | 16 GiB reserved | PC memory, with copies for the GPU | refreshed from the writers' notices only | (title does not read it back) |
| Cached GPU memory the title reads back | varies | PC memory, **opened in place** as a host heap | (the card reads it in place) | the GPU writes it in place, nothing to land |
| The rest | | PC memory, with copies for the GPU (the shadow) as before | write watch and refresh at submission | compare and landing as before |

```
        title's CPU                                        the card (GPU)
  ┌──────────────────────┐                         ┌──────────────────────────┐
  │ PC memory (RAM)      │                         │ VRAM                     │
  │                      │   stores, via the BAR   │                          │
  │  card pools' 47 MiB ─┼────────────────────────►│ GPU upload heap          │
  │  (mapped from VRAM)  │                         │  (same address as title) │
  │                      │  sweep + batched upload │                          │
  │  1277 MiB pool ──────┼────────────────────────►│ pool mirror (tiles)      │
  │                      │   (no copy-back)        │  textures detiled here   │
  │                      │  notices → refresh      │                          │
  │  16 GiB arena ───────┼────────────────────────►│ arena copies             │
  │                      │                         │                          │
  │  cached read-back  ◄─┼──── GPU writes in place over PCIe (no landing)     │
  │  descriptor heap ────┼─ hooked records ───────►│ host descriptor heap     │
  └──────────────────────┘                         └──────────────────────────┘
```

## Defaults, and turning one off

All of these are defaults of **`victory play`**, which is also what
`victory.exe` does when started with no command (a double click):
`apps/victory/src/play.rs`, `SETTINGS`:

```
VICTORY_CARD_POOLS=185:38:47
VICTORY_HEAP_HOOKS=1
VICTORY_CARD_FILLS=1
VICTORY_ARENA_UPLOAD=1
VICTORY_LAND_IN_PLACE=2
VICTORY_POOL_MIRROR=1277
VICTORY_POOL_MIRROR_TEXTURES=1
VICTORY_POOL_BACK=0
VICTORY_POOL_COHERENT=1
VICTORY_POOL_COHERENT_DIFF=1
VICTORY_POOL_COHERENT_NARROW=1
VICTORY_NO_GUARDS=1
VICTORY_COMING_AT_SUBMIT=1
VICTORY_SUBMIT_FRAMES=2
VICTORY_SUBMIT_DEPTH=128
VICTORY_WINDOW_KB=256
VICTORY_WINDOW_TAILS=1
VICTORY_STREAM_BOUND=1
```

A `play` start clears every `VICTORY_*` variable from its environment (except
paths and a few input settings) before it puts its settings in, so **a
variable set in your shell does not reach it**. A switch you set explicitly
wins over the default in either of these ways:

- on the command line: `victory.exe play "D:\Games\MyDump\game_scarlett_master.exe" --set VICTORY_POOL_MIRROR=0`
  (Steam launch options take the same `--set`);
- a line in `%LOCALAPPDATA%\victory\victory-settings.txt` (or under
  `VICTORY_HOME`): `VICTORY_POOL_MIRROR=0`. A line with an empty value,
  `VICTORY_POOL_MIRROR=`, removes the default instead.

`0` turns each of the on/off switches off; `VICTORY_POOL_BACK=1` puts the
pool's copy-back back in, and `VICTORY_POOL_COHERENT=0` leaves the CPU writes
over shader-written ranges out again (faces freeze). The submit frames are numbers, not
on/off: `VICTORY_SUBMIT_FRAMES=1` and `VICTORY_SUBMIT_DEPTH=64` (or empty
lines for both) are the layer's own behaviour from before; `VICTORY_SUBMIT_FRAMES=0`
is stricter still (the present waits until its own frame is sent). Turning
one off is the first thing to try if you suspect the memory model for a
problem, one switch at a time, and say which one made the difference when you
report it at `https://github.com/SandBar-developer/VIctory-SandBar`.

The script launcher `scripts\play-nvidia.ps1` starts `victory run` with its
own list of settings, which does **not** include the memory model. To try it
there, add the switches with `-More`:

```powershell
scripts\play-nvidia.ps1 -Exe 'D:\Games\MyDump\game_scarlett_master.exe' -More @{
  VICTORY_CARD_POOLS='185:38:47'; VICTORY_HEAP_HOOKS='1'; VICTORY_CARD_FILLS='1'
  VICTORY_ARENA_UPLOAD='1'; VICTORY_LAND_IN_PLACE='2'; VICTORY_POOL_MIRROR='1277'
  VICTORY_POOL_MIRROR_TEXTURES='1'; VICTORY_POOL_BACK='0'
  VICTORY_POOL_COHERENT='1'; VICTORY_POOL_COHERENT_DIFF='1'; VICTORY_POOL_COHERENT_NARROW='1'
  VICTORY_NO_GUARDS='1'; VICTORY_COMING_AT_SUBMIT='1'
  VICTORY_SUBMIT_FRAMES='2'; VICTORY_SUBMIT_DEPTH='128'
  VICTORY_WINDOW_KB='256'; VICTORY_WINDOW_TAILS='1'; VICTORY_STREAM_BOUND='1' }
```

`VICTORY_MEMORY_MODEL=optimistic` (for `victory run`) sets only the first part
of the model (card pools, card fills, arena upload, land in place), and only
where they are not set by hand.

## Measured results

One machine, one scene. Do not read these as a promise for other PCs.

- **Setup**: RTX 3080 10 GB with resizable BAR, Ryzen 9 7900X3D; Series S
  profile, 1280x720; no ray tracing, no DLSS, no frame generation; the
  diagnostics build; `victory play` settings; the normal view, about 5,500
  draws a frame.

| | At the start of this work (`victory play`, before the fork's defaults) | Current defaults (`sandbar` at `8ddd9939`) |
|---|---|---|
| Frame rate | 21.7-22.7 fps | **26.0 fps** |
| Frame time | | **38.5 ms** |
| 1% low | about 10 fps | **14.7 fps** |
| 99th percentile frame | | 68.1 ms |
| Card time in the title's lists | | 25.9 ms a frame |
| Video memory | | about 700 MB less than with the pool's copy-back |

Before the pool's copy-back was left out, the same defaults measured
22.4-24.1 fps (1% low about 11-14 fps, card busy about 88-94%) over several
unattended runs.

Single runs along the way, before the submit frames: the fork's defaults
first gave 23.0 fps (1% low 12.0, card busy 92.8%, preparing on the
submitting thread 32.4 ms median against about 36-43 ms before); with the
process-memory walk off, 24.1 fps (1% low 13.9, about 93%, 30.6 ms). The
submit frames left the frame rate the same within noise (see their section).

The title's own threads, measured when `VICTORY_NO_GUARDS` and
`VICTORY_COMING_AT_SUBMIT` were added (pool mirror on, same machine):

- waiting for the guards: **22 ms → 0.1 ms** a frame;
- waiting at the title's list close: **12.4 ms → 0.2 ms** a frame;
- and, with the submit frames, waiting at presents: **11.8 ms → 0** a frame.

Other single measurements on the same machine are in the sections above
(descriptor heap 35 ms → 1.3 ms; constant fills 37 ms; landing ~6 ms).

Title thread priorities: `victory play` keeps the layer's default (the
title's idle-priority threads raised to below normal), while
`scripts\play.ps1` sets `VICTORY_TITLE_PRIORITIES=0` (as the title asks). One
run with the layer's default measured 23.2 fps against 22.4-22.5 fps with
`=0`, within noise.

The layer no longer holds the title back: what each present waits on is
mostly the title's own threads, and the rest of the frame rests on the
layer's submitting thread and on the card.

**What limits it now.** The title runs a frame ahead of the card: it builds the
next frame while the card draws this one. So a frame takes as long as the
**slower** of the two, the title's own CPU work or the card's work, and which one
that is depends on your CPU and graphics card. On the PC above the card is busy
about 87% of the time, so it is close to being the limit, with the title's own
game code (about 28 ms a frame on a Ryzen 9 7900X3D) right behind. A faster
card should help until the CPU side is the limit; a card with more video memory
should help most on the Series X profile, which fills a 10 GB card. **This needs
more testing on other graphics cards**: please report your card, its video
memory, the profile and the frame rate.

**Series X profile.** It gets its own sizes (its write-combined GPU pool is
2199 MiB, which the pool mirror takes; the 185 MiB reservation is the same on
both). Measured once on the same PC, release build, with the current defaults:
about 10-13 fps at 1920x1080 without DLSS, and **about 21 fps with DLSS
Performance to 2560x1440** (the card about 87% busy, video memory full at 9.6 of
10 GB with textures waiting for room). It ran without problems in three short
runs; card pools on it hung a PC once in early testing, before the fixes the
model has now, so treat it as lightly tested.

**Resizable BAR placement may be unstable.** Card pools put part of the game's
memory in the card's memory through resizable BAR, at the address the game
expects; that is new and has been tried on one card and driver. Card pools need
resizable BAR on and a recent Windows 11. If they cannot be made (resizable
BAR off, Windows 10, or the placement fails), the game goes on without them, a little slower, and **a message box says
what failed**: press Ctrl+C in it to copy the text, then Yes to open the report
form and paste it there with your log. `VICTORY_CARD_POOLS_POPUP=0` keeps the
message in the log only.

## Known limits and open work

- **Measured mostly with the Series S profile.** The Series X profile gets its own
  sizes: `victory play` gives the pool mirror the Series X pool's 2199 MiB
  (Series S: 1277); the 185 MiB reservation card pools split is the same size
  on both. It has been measured only once with the memory model (see "Series X
  profile" above): card pools on it hung a PC once in early testing, before the
  fixes the model has now.
- **Resizable BAR is required for card pools.** Without it they are not made
  and the reservation falls back to how it was made before; that fallback is
  untested.
- **Some faces still load gray at times.** Likely VRAM pressure on a 10 GB
  card: the pool mirror's tiles are not counted against the texture budget.
- **About 3.4 GB of shadow windows still live in PC memory** and are read by
  the GPU over PCIe. `VICTORY_INPLACE=3` and `VICTORY_INPLACE_VIEW=1` only
  place such windows when they are created; nothing moves them later.
- **The 1,795 MB write-combined reservation** the title fills with
  `XMemMapPhysicalPages` is remapped about 520 times a second, and still goes
  through the shadow. Planned: a page-table mirror, with card tiles per
  physical page and a fault on the first write.
- **The title's own threads now set the pace**: with the submit frames, about
  28 ms of a ~35 ms frame is the present waiting on them (one timeline), so
  the frame rate did not rise with the title's waits gone.
- **`/HIGHENTROPYVA:NO`** puts the layer's own memory among the title's. The
  Series S profile was unaffected in six runs; the Series X profile's 6.5 GB
  heap found its address window fragmented.
- **Windows and D3D12 cannot share pages between CPU and GPU without copies**
  the way a driver patch can. [lobomfz/VIctory-xmem](https://github.com/lobomfz/VIctory-xmem)
  does that on Linux with RADV and was the inspiration for placing title
  memory by residency here; on Windows the closest tools are GPU upload heaps
  (card memory the CPU maps) and `OpenExistingHeapFromAddress1` (PC memory the
  GPU maps), which is what this fork uses.
- Not used yet, because they showed no gain or broke something: the arena
  mirrored on the card (`VICTORY_ARENA_MIRROR=1`), the card's diff of landings
  (`VICTORY_LAND_GPU_DIFF`), and the whole 1277 MiB pool in card memory
  (`VICTORY_CARD_WC_POOL`).

## See also

- [unified-memory-audit.md](unified-memory-audit.md) and
  [unified-memory-classes.md](unified-memory-classes.md): the shadow's memory
  classes and copy-back as inherited from earlier VIctory forks.
- [copy-bridges.md](copy-bridges.md): placed copies and the copy machinery.
- [memory-separation.md](memory-separation.md) and
  [windows-memory.md](windows-memory.md): commit, RAM and VRAM limits on
  Windows.
