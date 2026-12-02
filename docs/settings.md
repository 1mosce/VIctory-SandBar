# Settings and controls

The in-game F1 menu, controls and pads, and picking a GPU. Moved here from the
README. Back to the [README](../README.md).

## Choosing a GPU on a PC with more than one

If VIctory picks a different GPU than you intended, open PowerShell in the
folder containing `victory.exe`. Set `VICTORY_ADAPTER` and launch from the same
window.

```powershell
$env:VICTORY_ADAPTER = 'RTX 5070 Ti'
.\victory.exe
```

Replace `RTX 5070 Ti` with a distinctive part of your GPU's name. VIctory
uses the first hardware adapter whose name contains that text, ignoring case.
If no name matches, it uses its default selection. Check the `adapter` field
on the `host device on the card` line in the play log to see which GPU it chose.

## In the game

In F1, **CONTROLS** selects Auto, Keyboard, Gamepad, or DualSense (Native). Save and restart to apply it. Auto keeps the mixed input behavior. Keyboard uses keyboard gamepad emulation. Mouse capture remains a separate setting for Auto and Keyboard. Gamepad accepts XInput and uses native Sony HID when XInput is unavailable. DualSense (Native) reads the original DualSense and DualSense Edge over USB or Bluetooth, even if a virtual XInput pad is present.

- **F1** brings up the settings menu (arrow keys + Enter, or mouse hover,
  left-click `<`/`>`/actions, right-click back/close, and scroll wheel): DLSS,
  frame generation, frame rate cap, `VEHICLE AUTO-CENTER`, and more.
- For controller navigation in F1, set `VICTORY_MENU_PAD=menu` before
  launch. Open F1 with the keyboard or a spare controller button mapped
  to F1 in your input software. On the physical pad in slot 0, D-pad
  up/down picks a row, left/right changes its value, A (Cross) activates it
  and B (Circle) goes back. Select **STATS PANEL (F3)** to toggle F3.
- To also open or close F1 with L3+R3, use `VICTORY_MENU_PAD=1`. Press the
  two sticks within 250 ms of each other while they overlap. Release both
  to rearm. When the game uses that pad, both clicks reach it on their original samples,
  so this shortcut can also trigger a game binding. Use `menu` with a
  dedicated F1 binding if the game uses that combination.
- Controller navigation is off by default. It takes only fresh navigation
  presses while F1 is open, focused and has no controller toggle pending.
  A consumed press stays held back until release or focus loss. In the
  background the full pad passes through. Other controller slots, analog
  sticks and triggers pass through.
- In mouse and keyboard mode, the menu can still read the slot-zero XInput
  pad while the game keeps its keyboard and mouse input. In **Key Bindings**,
  select a row with A, then press the keyboard key or mouse button to assign.
  B cancels a pending assignment or returns to Settings.
- **F3** shows the stats panel (frame rate, frame generation, draws, GPU and
  memory numbers).
- **Pads**: Xbox (XInput) pads, PlayStation 4 and 5 pads, and generic HID
  pads (DirectInput pads), such as the no-name USB pads sold as "PC
  Controller" or "USB Gamepad" (tested with a DragonRise "PC Controller",
  0079:0126). An Xbox pad, while one is connected, is read instead of them.
  Generic pads do not rumble. Their buttons follow the PlayStation
  look-alike layout (Logitech and Nintendo pads get those makers' usual
  numbering, not tested here). A flight stick or a wheel is read as a pad
  too; if one moves the camera by itself, turn generic pads off (below). If
  yours comes out wrong, run `victory.exe pads` in a command prompt and
  press each button: it shows the number each one sends. Then add a line
  `VICTORY_PAD_BUTTONS=` to `%LOCALAPPDATA%\victory\victory-settings.txt`,
  with the numbers for A,B,X,Y,LB,RB,LT,RT,View,Menu,LS,RS (A is the bottom
  button). The default is `VICTORY_PAD_BUTTONS=3,2,4,1,5,6,7,8,9,10,11,12`.
  `VICTORY_GENERIC_PADS=0` turns generic pads off (`VICTORY_DUALSENSE=0`
  turns off only the PlayStation pads).
- **F8** toggles vehicle camera auto-center bypass live (bypassed by default;
  `VICTORY_VEHICLE_AUTO_CENTER=1` or **F1 > VEHICLE AUTO-CENTER** re-enables it).
- **F9** manually toggles mouse cursor capture; **`[`** / **`]`** step mouse
  sensitivity down/up by 15%.
- **Native 1:1 mouse aiming & keyboard controls** (`VICTORY_NATIVE_MOUSE=1` by
  default; `=0` falls back to `VICTORY_MOUSE_CAPTURE`):
  - **Camera & menus**: raw mouse deltas drive 1:1 camera radians with native
    ADS/zoom scaling, and automatically release/restore the cursor on the Pause
    menu, Map, Shop/Modal UI, and the **F1** overlay (click back in to re-lock
    without firing or aiming).
  - **World Map (`VICTORY_MENU_MOUSE=1` by default)**: drag with `LMB` (past
    4 px threshold) or `MMB` for 1:1 cursor-anchored panning, `LMB` click =
    `A` (select / waypoint), `MMB` click = `X`, `RMB` = `B` (back), wheel =
    native cursor-pivot zoom in/out, `Mouse4`/`Mouse5` = `LB`/`RB` tabs.
  - **In-game menus (`VICTORY_MENU_MOUSE=1` by default)**: hover mouse to
    select menu items, `LMB` = `A` (select), `RMB` = `B` (back), scroll wheel =
    fast D-pad `Up` / `Down`, `Mouse4`/`Mouse5` = `LB` / `RB` tabs.
  - **On foot / aircraft**: `WASD` move/pitch, `LMB` = RT (fire), `RMB` = LT
    (aim), `MMB` / `H` / `Ctrl` = R3, `Shift` / `F` = L3, `Space` / `Enter` = A,
    `R` / `Backspace` = B, `X` / `Y`, `Q` = LB, `E` = RB, `Esc` = Menu,
    `Tab` = View, Arrow keys = D-pad (when no controller is attached, `IJKL` and
    `Z`/`C` also drive the stand-in right stick and triggers).
  - **Radial wheel (`Q`)**: moving the mouse selects sectors; scrolling the
    mouse wheel cycles sub-slot items via `RT` / `LT` (`VICTORY_WHEEL_SCROLL_INVERT=1`
    inverts wheel direction).
  - **Driving (non-aircraft vehicles)**: `W` = RT (throttle), `S` = LT
    (brake/reverse), `A`/`D` steer, `LShift`/`LCtrl` pitch forward/back
    (bikes/boats), `Space` = A, `E` = RB (handbrake), `F` = L3 (horn), `MMB` = R3
    (look behind), and when the radial wheel is closed `RMB` = LB / `LMB` = RB.
  - **Tuning env vars**: `VICTORY_MOUSE_SENS` (default `0.0015`),
    `VICTORY_MOUSE_INVERT_Y=1`, `VICTORY_WHEEL_SENS` (default `0.008`),
    `VICTORY_WHEEL_SCROLL_INVERT=1`, `VICTORY_MAP_DRAG_SENS` (default `2.5`),
    `VICTORY_MAP_DRAG_INVERT=1`, `VICTORY_MENU_MOUSE=0`,
    `VICTORY_VEHICLE_AUTO_CENTER=1`, `VICTORY_NATIVE_MOUSE=0`. With native
    aiming disabled, the existing **F1 > MOUSE AND KEYBOARD** mode uses the
    custom keys and sensitivity in `bindings.ini`.

Prompts follow the F1 settings only, nothing is detected: Xbox button prompts
by default, keyboard keys when CONTROLS is KEYBOARD or MOUSE AND KEYBOARD is on.
Animated hold prompts keep their original icons. A custom mouse-and-keyboard
bindings file keeps the gamepad pictures.

## The F1 menu: every setting explained

Press **F1** while playing to open the settings menu. Use the arrow keys and
Enter, or the mouse. **Left and right** change the highlighted setting. On the
PAGE row they turn the page. The three lines at the bottom of the menu say what
the highlighted row does.

- **Changes are saved as you make them** to
  `%LOCALAPPDATA%\victory\victory-settings.txt` (or `VICTORY_HOME`).
- **Most settings apply at the next start.** Use **SAVE AND RESTART NOW** to
  apply them right away. The ones marked *live* below change at once.
- **A value in amber** is one you changed from the default.
- This guide is for **v2026.11.30.04 and later**. That version split the menu
  into pages and added PRESETS and the STATS PANEL page. Older releases have
  most of the same rows in one long list.

**Default** is what a fresh install starts with, and what RESET ALL TO PLAY DEFAULTS
brings back. A preset changes the rows it sets.

How to read the **Performance** column:

- **Faster** or **slower** is the effect on frame rate.
- **GPU** means the setting changes work done by the graphics card.
- **CPU** means it changes work done by the processor.
- **RAM** and **VRAM** mean it changes memory use.

To see what holds back *your* frame rate, turn on **WHAT LIMITS FPS (F2)**. It
names the bottleneck (the card, the CPU, or shaders still being built) and
suggests what to change.

### On every page

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **PRESETS** | CUSTOM, ULTRA PERFORMANCE, LOW, MEDIUM, HIGH, VERY HIGH, MAX (HIGHEST QUALITY) | **CUSTOM** | Sets resolution, console, DLSS, ray tracing and the lighting rows at once (see the table below). Changing any of those rows afterwards turns it back to CUSTOM. Needs a restart. | The biggest single lever. ULTRA PERFORMANCE gives the most fps and uses the least memory. MAX is the heaviest by far. |
| **PAGE** | PICTURE, LIGHTING, MEMORY, FRAME GENERATION, DISPLAY AND INFO, STATS PANEL, CONTROLS, TOOLS, ADVANCED | **PICTURE** | Which group of settings is shown. Never saved. The menu always opens on PICTURE. | None. |

What each preset sets:

| Preset | Console | Resolution | DLSS | Ray tracing | Lighting rows | Repainted textures |
| --- | --- | --- | --- | --- | --- | --- |
| ULTRA PERFORMANCE | Series S | 960x540 | Performance | Off | Off (light estimate, reflection estimate, fog cap and gray shadow lift all off) | Off |
| LOW | Series S | 960x540 | Performance | Off | On | Off |
| MEDIUM | Series S | 1280x720 | Quality | Off | On | Off |
| HIGH | Series X | 1920x1080 to 2560x1440 | Quality | Off | On | Off |
| VERY HIGH | Series X | 2560x1440 | DLAA (native) | Software | On | Off |
| MAX | Series X | 3840x2160 | DLAA (native) | Hardware | On | Every 4 frames |

ULTRA PERFORMANCE also keeps memory use low. Water light and the two left-out
passes (see LIGHTING) stay at their defaults in every preset.

### PICTURE

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **RESOLUTION** (Series X) | 2560X1440, 1920X1080 TO 2560X1440, 3840X2160 | **2560X1440** | The size the game draws at. "1920x1080 to 2560x1440" draws at 1080p and shows the result at 1440p. | One of the largest GPU costs. 1440p draws about 1.8 times the pixels of 1080p. 4K draws 2.25 times the pixels of 1440p and uses much more VRAM. |
| **RESOLUTION** (Series S) | 1280X720 (THE GAME), 1113X626, 960X540, 640X360 (ARMS FLICKER) | **1280X720 (THE GAME)** | Series S sizes; the picture shown is 1920x1080. Anything other than 720 needs DLSS (720 = Quality, 626 = Balanced, 540 = Performance, 360 = Ultra Performance). No DLAA on Series S: it stops the game during boot. | Smaller is faster. Avoid 640x360: the character's arms flicker. |
| **CONSOLE** | SERIES X, SERIES S (FASTER) | **SERIES X** | Which Xbox the game believes it runs on. Series X has more detail, longer view distance and larger textures. Series S is the cut-down version. | **Series S is much lighter** on GPU, CPU, RAM and VRAM. Use it on 8 GB cards or slower PCs. Series X looks better. |
| **DLSS** | QUALITY, BALANCED, PERFORMANCE, ULTRA PERFORMANCE, DLAA (NATIVE), OFF | **QUALITY** | NVIDIA upscaling. The game draws a smaller picture and DLSS rebuilds it at full size. DLAA draws at full size and uses DLSS only to smooth edges. Needs an RTX card. OFF shows the picture exactly as the game draws it. | Quality > Balanced > Performance > Ultra Performance, from best looking to fastest. DLAA is the slowest DLSS mode (native resolution) and the sharpest. OFF costs nothing extra but has no upscaling. |
| **DLSS MODEL** | DEFAULT, AUTO (BY MODE), K, J, M, L | **DEFAULT** | Which DLSS model does the upscaling. DEFAULT is the one the game ships with. AUTO uses NVIDIA's recommendation for the mode: M for Performance, L for Ultra Performance, K otherwise. | Small differences in sharpness and ghosting. The newer models (K, M, L) cost a little more GPU time. |
| **RAY TRACING** | OFF, SOFTWARE, HARDWARE | **OFF** | The game's ray-traced light, shadows and reflections. SOFTWARE runs them in shaders. HARDWARE runs them on the card's RT cores and is still a trial. With OFF, the LIGHT ESTIMATE stands in for them. | **Big GPU cost** either way. HARDWARE also uses a lot more VRAM (above 10 GB at Max). OFF is by far the fastest. |
| **GPU** | AUTO, then each graphics card in the PC | **AUTO** | Which card runs the game on a PC with more than one. AUTO uses the card the monitor is plugged into, otherwise the one with the most memory. | Pick your fastest card if AUTO picks wrong. |
| **FRAME RATE CAP** | NONE, 120, 60, 30 (THE GAME) | **NONE** | The most frames per second shown. 30 is what the console runs at. | A cap that your PC can always reach keeps frame pacing even, the card cooler and quieter. It never raises fps. |

### LIGHTING

These settings exist because, without ray tracing, the game would leave
some places unlit. They make up for what ray tracing would have provided.

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **LIGHT ESTIMATE** | 0.8, 1, 0.5, OFF | **0.8** | Light for places the game normally lights with ray tracing, made without it. Higher is brighter in shade and indoors. With OFF, rooms and shadows get much darker. | Very small. |
| **GRAY SHADOW LIFT** *(live)* | 0% (OFF) to 100% (MAX), in steps of 10% | **0% (OFF)** | Brightens the darkest pixels of the picture, before the HUD is drawn. For scenes that look too dark on your screen. | None. |
| **NEUTRAL PROBE LIGHT** | ON, OFF | **ON** | Where the light estimate finds no light, use plain gray light instead of a colored tint. No effect with ray tracing on, or with LIGHT ESTIMATE off. | None. |
| **REFLECTION ESTIMATE** | ON, OFF | **ON** | Reflections show a stand-in for what they would reflect, instead of just the sky. It can produce odd colors: turn it off if reflections look wrong. | Very small. |
| **FOG CAP** | 1, 1.5, 2, NONE | **1** | The brightest fog and haze may get. Lower keeps fog from glowing. NONE leaves fog as the game makes it. | None. |
| **WATER LIGHT** | OFF, ON | **OFF** | ON lights the water by its depth. OFF makes the water darker and bluer. It is off by default because ON showed dark blocks underwater on some cards. | OFF is a little faster. |
| **DECAL DEFRAG AND HEAT HAZE** | RUN, HEAT HAZE LEFT OUT, BOTH LEFT OUT | **RUN** | Two passes of the game: one compacts the memory its decals live in, the other draws heat shimmer. Both were skipped before (one was slow, the other smeared behind characters); both are fixed and cost next to nothing now. | HEAT HAZE LEFT OUT if you see smearing around characters with DLSS or frame generation. |
| **REPAINTED TEXTURES** | OFF, EVERY FRAME, EVERY 4 FRAMES | **OFF** | How often to look for textures the game redraws without saying so (screens, dynamic signs). More often shows changes sooner. | **Costs CPU time**: EVERY FRAME is the most expensive. OFF uses the normal checks. |

### MEMORY

This fork's memory model (card pools, pool mirror and the rest) has no rows in
the menu: see [docs/memory.md](memory.md) to turn its parts off.

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **VIDEO MEMORY LIMIT** | AUTO, 4 GB, 6 GB, 8 GB, 10 GB, 12 GB | **AUTO** | The most video memory (VRAM) the game aims to use. AUTO is what Windows says the card can give. A lower limit leaves room for other programs (browser, recording, Discord), but textures may load later. | Set it **below** your card's size if you get stutters or "out of memory" crashes with apps open. Setting it higher than the card has does not help. |
| **SOFT VIEWS (NO CUT FREEZES)** | ON, OFF | **ON** | Memory that the game maps at two addresses is kept as copies rather than as Windows views, which froze the game at cutscene cuts. | ON avoids freezes. It uses a little more RAM. |
| **TEXTURE NO WAIT** | ON, OFF | **ON** | A texture that is still loading is shown with whatever has arrived instead of the game waiting for all of it. | ON gives **fewer stalls**. A texture may look blurry for a moment. |
| **SKIP BIG COPY-BACKS** | ON, OFF | **ON** | What shaders write into big buffers stays on the card instead of being copied back to the PC every frame. | ON is **faster**. Turn it OFF only to test whether part of the picture is missing. |

### FRAME GENERATION

Frame generation adds frames that are made between the game's own frames.
Motion looks smoother, but the game itself does not run faster, and your
input gets slightly more delay.

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **FRAME GENERATION** | OFF, 2X, 3X, 4X, 5X, 6X (MOST) | **OFF** | How many frames are shown for each frame the game makes. 2X needs an RTX 40 or later (or FSR 3 or the mod on older cards). 3X and more need an RTX 50. | Raises the **shown** fps, not the game's own fps. It costs some GPU time and VRAM. Works best when the game already reaches 30 fps or more. |
| **FRAME GEN TYPE** | AUTO, DLSS, FSR 3 (OLDER CARDS), FSR 4 (EXPERIMENTAL) | **AUTO** | Which frame generation is used. AUTO picks DLSS on RTX 40 and later, and AMD FSR 3 (2x only) on older cards. FSR 3 needs DLSS upscaling on. | DLSS frame generation paces frames better. FSR 3 works on RTX 20 and 30 cards. |
| **FRAME GEN PAUSED IN MOVIES** | OFF, ON | **OFF** | ON pauses frame generation while the game plays a video. In the open world the game handles a video almost every frame, so ON can leave frame generation off the whole time. | Leave it OFF unless videos look wrong. |
| **MFG UNLOCKER (MOD, RTX 20/30)** | OFF, ON | **OFF** | A third-party mod, not ours, that lets RTX 20 and 30 cards run DLSS frame generation. With ON, it is downloaded from its GitHub at the next start. NVIDIA does not support it: if the game fails, turn it off. | Like DLSS frame generation, on cards NVIDIA does not offer it for. |
| **FORCE 3X ON RTX 40 (MOD)** | OFF, ON | **OFF** | 3x DLSS frame generation on RTX 40 through the same mod. RTX 40 has no flip metering, so pacing is less even than 2x. | More shown frames, less even pacing. |

### DISPLAY AND INFO

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **WHAT LIMITS FPS (F2)** *(live)* | OFF, ON | **OFF** | A line at the top says what holds your frame rate back (the card, the CPU, or shaders still being built) and what may help. **F2** turns it on or off while playing. | Negligible. The best first step when the game runs slowly. |
| **FPS AT THE TOP** *(live)* | ON, OFF | **ON** | The line at the top of the screen with the frame rate and how long each frame takes. | Negligible. |
| **FULLSCREEN (NO BORDER)** | OFF, ON | **OFF** | ON fills the screen with a borderless window. OFF is a normal window you can move and resize. | No real difference. |

### STATS PANEL

**F3** shows or hides the panel while playing. Every row on this page is
*live*.

| Setting | Options | Default | What it does |
| --- | --- | --- | --- |
| **STATS PANEL (F3)** | OFF, ON | **OFF** | The panel of numbers in the top corner. |
| **SEE-THROUGH** | OFF (SOLID), 25%, 50%, 75% | **OFF (SOLID)** | How much of the game shows through the panel's background. The text stays solid. |
| **FPS AND FRAME TIME** | SHOWN, HIDDEN | **SHOWN** | Frames per second, how long a frame takes, and the longest recent frame (stutters show up there). |
| **CONSOLE AND BUILD** | SHOWN, HIDDEN | **SHOWN** | Which console the game runs as, and which build of this program. |
| **RESOLUTION, DLSS, RAYS** | SHOWN, HIDDEN | **SHOWN** | The size drawn and shown, DLSS and its model, frame generation, and which ray tracing runs. |
| **GPU TIME AND DRAWS** | SHOWN, HIDDEN | **SHOWN** | How long the card works on a frame, and how long the game waits for it. A busy GPU means the card limits your fps. Also draws per frame, and draws skipped. |
| **GAME RAM AND VRAM** | SHOWN, HIDDEN | **SHOWN** | The RAM the game uses, and its video memory out of what Windows gives it, plus shared memory. |
| **CPU USE AND FREE RAM** | SHOWN, HIDDEN | **SHOWN** | How busy the CPU is (the game and the whole PC), free RAM, and how much more can be committed. |
| **PC SPECS (CPU, RAM, GPU)** | SHOWN, HIDDEN | **SHOWN** | Your CPU and its current clock, your RAM (size, speed, sticks), and your GPU and its video memory. Handy for screenshots in bug reports. |
| **GRAPHS** | SHOWN, HIDDEN | **SHOWN** | The last two minutes as graphs: fps, CPU use, RAM, VRAM. |
| **WHAT THE PANEL COSTS** | OFF, ON | **OFF** | How many microseconds the panel itself takes per frame. For testing. |


### CONTROLS

| Setting | Options | Default | What it does |
| --- | --- | --- | --- |
| **CONTROLS** | AUTO, KEYBOARD, GAMEPAD, DUALSENSE (NATIVE) | **AUTO** | AUTO shows controller prompts, or keyboard prompts when MOUSE AND KEYBOARD is on. KEYBOARD makes the game always see keyboard and mouse. GAMEPAD and DUALSENSE are controllers only; DUALSENSE reads a PlayStation 5 controller directly, over USB or Bluetooth. |
| **MOUSE CAPTURE** | OFF, ON | **OFF** | ON keeps the mouse inside the game window and hides the pointer while you play. |
| **MOUSE AND KEYBOARD** | OFF, ON | **OFF** | ON lets you play with keyboard and mouse, with keyboard prompts. The keys are set in KEY BINDINGS (saved in `%LOCALAPPDATA%\victory\bindings.ini`). |
| **KEY BINDINGS** | ENTER OPENS | **(no setting: a button)** | Opens the list of actions and their keys. Pick one, press Enter, then press the new key or mouse button. Needs MOUSE AND KEYBOARD on (and a restart after turning it on). |
| **VEHICLE AUTO-CENTER** *(live)* | OFF, ON | **OFF** | ON swings the camera back behind a vehicle you drive. OFF leaves the camera where you turned it. |
| **ENGLISH KEYBOARD** | OFF, ON | **OFF** | ON uses an English keyboard layout in the game window, so another language's input method does not take the keys. |

None of these change performance.

### TOOLS (SHADERS, SAVES, RESET)

| Action | What it does |
| --- | --- |
| **PRELOAD SHADERS (RESTARTS THE GAME)** | Saves, closes the game and builds every shader it knows of before starting again. That can take a while, but afterwards there are far fewer stutters while you play. Press Enter twice to confirm. Shaders are **not** preloaded unless you choose this. |
| **CLEAR SHADER CACHE (RESTARTS THE GAME)** | Deletes the built shaders and starts again. Use it if the picture is broken after an update. Expect stutters until the shaders are built again (or preload them). |
| **RESET ALL TO PLAY DEFAULTS** | Deletes your saved settings: the defaults return at the next start. Your game saves are kept. |
| **EXPORT SAVE** | Copies your game save into the `Saves` folder next to the game, as a zip you can share. Your settings are never included. |
| **IMPORT SAVE** | Loads a save from that `Saves` folder. |

These rows are on every page:

| Action | What it does |
| --- | --- |
| **CLOSE** | Closes the menu. Changes are already saved. |
| **SAVE AND CLOSE GAME** | Saves the settings and quits. Progress since your last in-game save is lost. |
| **SAVE AND RESTART NOW** | Saves the settings and restarts the game so they apply now. Progress since your last in-game save is lost. |
| **SAVE FOR NEXT START** | Saves the settings for the next start (changes are saved as you make them anyway). |

### ADVANCED (FOR TESTS)

These rows switch parts of how the console's work is translated for your PC.
**The defaults are the tested, fastest settings for most PCs.** Change one
only to test a problem, and change it back if nothing improves.

| Setting | Options | Default | What it does | Performance |
| --- | --- | --- | --- | --- |
| **EARLY DEPTH TEST** | ON, OFF | **ON** | Pixels hidden behind others are dropped before they are colored, as on the console. | ON is **faster**. OFF is only for tests. |
| **RELAY (SPEED, TRIANGLES)** | 2, 1, 0 OFF | **2** | Sends the game's drawing work to the card from a separate thread. Higher stages are faster. On some PCs they can show broken triangles: lower it if they do. | 2 has the least **CPU** time. |
| **CARD STEPS** | 2, 1, 0 OFF | **2** | Steps that used to make the CPU wait for the card are done on the card, in order. Lower it if the picture breaks. | 2 is **faster** (less CPU waiting). |
| **CONSTANTS AFTER PLACED COPIES** | OFF, ON | **OFF** | A fill that reads what a copy just wrote takes it from the card instead of waiting. | Faster on some PCs. A test. |
| **NARROW GPU BARRIERS** | OFF, ON | **OFF** | The waits between pieces of GPU work cover only what is used instead of everything. | Can be faster. Turn it OFF if the picture breaks. |
| **INDIRECT BATCH** | 2, 1, 0 OFF | **2** | Draws the game lets the card work out are sent in batches. Higher stages batch more. Lower it if parts of the picture go missing. | 2 is **faster** (less CPU). |
| **CARD COMPARES FROM (KB)** | 64, 1024 | **64** | The smallest game buffer whose changes are checked on the card instead of the CPU. 64 checks more buffers on the card. | 64 uses **less CPU**, a little more **VRAM**. |
| **CONSTANTS HEAP IN PLACE** | OFF, ON | **OFF** | The game's small graphics heap lives in card memory directly instead of as copies. | A test. Turn it OFF if the picture breaks. |
| **THIN LISTS** | ON, OFF | **ON** | The game's drawing calls are recorded on this program's own threads. Frame generation needs this or ASYNC SUBMIT. | Usually **faster**. |
| **JOIN PARTS** | 8, 1 (OFF) | **8** | How many parts of the game's work are sent to the card as one. 8 sends fewer, bigger pieces. | 8 uses **less CPU**. |
| **ASYNC SUBMIT (FRAME GEN WITHOUT THIN)** | OFF, ON | **OFF** | Work for the card is sent from a separate thread, in order. Lets frame generation run with THIN LISTS off. | Only needed with THIN LISTS off. |

### Quick advice

- **Slow?** Turn on WHAT LIMITS FPS (F2) first.
  - If it says **the card (GPU)**: turn RAY TRACING off, then lower RESOLUTION or use DLSS QUALITY/PERFORMANCE, then try SERIES S.
  - If it says **the CPU**: SERIES S helps the most. Resolution and DLSS help little, and frame generation smooths the motion without speeding up the game.
- **Stutters in the first minutes of a new version**: TOOLS > PRELOAD SHADERS.
- **Stutters or crashes with an 8 GB card**: use SERIES S, keep RAY TRACING off, and set VIDEO MEMORY LIMIT a little under your card's size.
- **Too dark**: raise LIGHT ESTIMATE to 1, or use GRAY SHADOW LIFT.
- **Odd colors in reflections**: turn REFLECTION ESTIMATE off.
- **Picture broken after an update**: TOOLS > CLEAR SHADER CACHE, then RESET ALL TO PLAY DEFAULTS if it is still broken.
