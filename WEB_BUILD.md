# Building Ball Swing for the web

One script builds the game as a web page: a folder to serve, and a zip ready for itch.io.

```bash
./build_web.sh
```

- Output: `target/web/ball_swing/` (serve this folder) and `target/web/ball_swing.zip`
  (`index.html` at its top, for itch.io). `CARGO_TARGET_DIR` is respected.
- About 3 minutes from cold on an M-series Mac (fat LTO, one codegen unit).

## Requirements

- **Where it sits.** This repo must be inside a checkout of the engine,
  github.com/Artistsyn/synful_quartz, as `synful_quartz/ball_swing_game`. Cargo finds the
  engine by path (`../quartz`, `../ramp`, `../prism`), and the script takes the page from
  `../forge_player/web/`. Built 2026-12-14 against synful_quartz `soulslike` 9ba377d.
- **Rust**, stable (built with 1.97.1), with the web target:
  `rustup target add wasm32-unknown-unknown`.
- **wasm-bindgen-cli at exactly the version in `Cargo.lock`** (0.2.130 now):
  `cargo install wasm-bindgen-cli --version 0.2.130 --locked`.
  The script checks and prints this command when they differ. After an engine pull changes
  `Cargo.lock`, read the version again.
- Optional: `wasm-opt` from binaryen (`brew install binaryen`; smaller wasm), and `brotli`
  (`brew install brotli`; a smaller download on itch.io). Without them the script warns and
  builds anyway.
- python3, zip and sips (on a Mac all come with the system or Xcode tools).

## What the page is

The page is the engine's own player page (`../forge_player/web/index.html`, see
`../forge_player/WEB_BUILD.md`), filled in with the title "Ball Swing" and landscape. It is used
from the engine, not copied, so fixes to it reach this game on the next build. It gives:

- a progress bar while the game downloads, then a **Play** tap (browsers only let sound start
  after a press, so Play also wakes the audio);
- a fault panel with the error as selectable text and a Reload button (`__quartzFault`, a Rust
  panic), and a "carry on" panel when the phone resets the graphics (`__quartzReset`); the last
  line names the GPU (`__quartzGpu`);
- saves and settings in the browser's storage (IndexedDB), read before the game starts;
- full screen on Play on phones, a "turn your phone sideways" cover when held upright, and the
  home-screen web app (manifest, icon) for an iPhone;
- a quiet console: warnings and errors only.

Unlike a Quartz Forge project, Ball Swing compiles its art and sound into the game
(`include_bytes!`), so its start pack is empty and the whole game is the wasm.

| File | What it is |
|---|---|
| `index.html` | The engine's page, title and orientation filled in |
| `main.js`, `main_bg.wasm` | The game (all its art and sound inside) |
| `main_bg.wasm.br` | The game, Brotli-packed (itch.io serves `.br` as Brotli) |
| `snippets/` | wasm-bindgen's inline JS (the engine's page hooks, kept files, audio) |
| `load.json`, `project.pack.0` | The download list, and an empty start pack |
| `manifest.webmanifest` | The home-screen app. `resources/icon.png`, when there is one, becomes its icons |

Sizes on 2026-12-14: the game is 76.5 MB (57.8 MB as Brotli; its art and sound are MP3, GIF
and PNG, which barely compress), the folder 136 MB, the zip 129 MB.

## Testing locally

WebGPU needs a secure context: `localhost` / `127.0.0.1` count. Any static server works; no
special headers are needed (the build is single-threaded).

```bash
python3 -I -m http.server 8765 --bind 127.0.0.1 --directory target/web/ball_swing
```

Open http://127.0.0.1:8765, wait for **Play**, press it. A plain server does not decode
`main_bg.wasm.br`; the page notices and fetches `main_bg.wasm` instead, so the local download is
bigger than on itch.io.

Faults show on the page itself. To reproduce a web-only fault natively, run with
`QUARTZ_WEB_PATHS=1 cargo run --release`: the engine then takes the web's one-thread paths.

## itch.io

The game's page is https://artistsyn.itch.io/cat-protocol. Upload with butler (on this Mac at
`/Users/user/FlowMake/tools/butler/butler`, already logged in):

```bash
../../../tools/butler/butler push target/web/ball_swing.zip artistsyn/cat-protocol:html5 --userversion <version>
```

1. The first time, on the project's edit page, mark the `html5` upload "This file will be
   played in the browser". Later pushes keep that.
2. Viewport: a landscape size such as 1280 x 720. Tick "Mobile friendly" (landscape) and
   "Fullscreen button".
3. itch.io limits: 1,000 files, 500 MB in all, 200 MB per file. The script warns past them.

## Rules for game code the web build reaches

The web build has **one thread, no clock in `std`, and no file system**. Each of these compiles
and then panics at run time in the browser, so a native build and the tests cannot catch them:

- **Threads.** Never `std::thread::spawn` or `std::thread::scope`. Use
  `quartz::background::Background::run("name", work)`: a thread natively, and on the web the
  engine runs the job between ticks. Work that splits across threads checks
  `quartz::background::Background::has_threads()` and runs one piece after another when it is
  false (see `compute_bg_images_inner`). A spawn left in shows as
  `failed to spawn thread: ... operation not supported on this platform` after Play.
- **Clocks.** Never `std::time::Instant` or `std::time::SystemTime`. Use `web_time::Instant`,
  `web_time::SystemTime` and `web_time::UNIX_EPOCH` (the `web-time` crate, which is std's own
  natively). Also no `recv_timeout` / `park_timeout`. `std::time::Duration` is fine.
- **Files.** Saves go through `quartz::kept_files::KeptFiles` (`read_text`, `write`, `exists`,
  `remove`): files on disk natively, the browser's storage on the web. Profiles
  (`src/profile.rs`) and the leaderboard (`src/leaderboard.rs`) do. Assets are
  `include_bytes!`, never read from disk.
- `QUARTZ_WEB_PATHS=1` runs these paths natively for the engine, but a native thread spawn
  still succeeds there; only the browser proves a spawn is gone. Search before a web build:

  ```bash
  grep -rn "thread::spawn\|thread::scope\|std::time::Instant\|std::time::SystemTime\|std::fs" src \
      | grep -v "src/headless.rs\|src/sim_tests.rs\|src/render_tests.rs\|src/bin/"
  ```

  The headless driver and the tests are native-only and may use all of these.

## Traps

- **A build that fails leaves the old page in place.** The script removes the page folder first,
  so a failed build leaves no page; a failed `cargo build` stops before that. Check the time of
  `target/web/ball_swing/main_bg.wasm`.
- **`strip = true` in the release profile** drops the wasm section wasm-bindgen reads for the
  wasm features. The script sets `CARGO_PROFILE_RELEASE_STRIP=false` for web builds only.
- **No `+simd128`**: on a phone it made the engine's physics slower (engine A/B, 12-04).
- **The panic text is in the console, not always on the panel.** A panic before the graphics
  start may show only `RuntimeError: unreachable` on the panel; the console (or the Browser
  pane's console) has the `panicked at ...` line with the file and line.
- **The whole game is one wasm.** Its art and music download before Play. Moving the music
  (the biggest part) to the engine's late pack would need the game to read it through the
  engine's project files instead of `include_bytes!`.

## Memory: a phone's browser holds far less than a desktop

An iPhone kills a page that holds too much memory and Safari reloads it with no message (the
game just restarts from "Loading"). Apple publishes no figure; reports put a tab at roughly
300-500 MB, less with other apps open. Web memory is never given back, so the peak is what
counts. On 2026-12-15 the game reached 3 GB on the profile screen and ~3.3 GB in a run; it is
now ~0.5 GB on the profile screen and ~0.7-0.8 GB in a run (native heap, which tracked the web
heap within 4%).

- **Build pictures at the size they are seen, not the virtual 3840x2160.** Full-screen pictures
  use `constants::SCREEN_PICTURE` (2560x1440); shop cards are one shared card plus a small face;
  boss arenas use `images::ARENA_TEXELS_PER_UNIT`.
- **Keep pixel art at its own size and mark it** (`AnimatedSprite::mark_frames(true)`,
  `quartz::set_pixel_art`): the GPU's nearest sampling is the nearest enlargement, for free.
  Glows trace such art at its drawn size (engine 29be0d3).
- **Never decode every frame of a clip ahead.** `shop_demos.rs` plays the shown clip a frame at a
  time; the old warm-up held 1.5 GB.
- **Keep one of a set, not the set.** The sky keeps only the picked background colour
  (`build_scene.rs` `Palette`); the hangar builds only the next station's outside.
- **Measuring:** the 2026-12-15 hand-off (`HANDOFF_iphone_memory.md`, kept in the session's
  notes) used a counting global allocator with a census of live allocations by call site, run
  natively with `QUARTZ_WEB_PATHS=1`. On the web: `(await (await import('./main.js')).default())
  .memory.buffer.byteLength` in the page's console, once a second while playing.

## Effects and visuals sit where the physics step left things (every platform)

A phone makes this obvious: a slow frame runs several ticks, and a visual placed from the wrong
data trails or leads the ball. Fixed on 2026-12-15 (ee2a556 and around it) after the rope missed
the ball by up to 81 px and the air shield, the MYSTIC strands, Omni's aim line and the ability
burst ring drifted. **Agents working on this game: read this section before adding or changing
any effect, attachment, line, ring, beam, tether or marker that follows something that moves.**

### Order of one tick (quartz `canvas/events.rs` `on_event`)
1. The game's `on_update` callbacks and custom events (`do_grab` / `do_release`).
2. `update_objects`, then the plugins' `on_update`.
3. The crystalline step: equal substeps, collisions, then the plugins' `on_post_solve`; emitters
   re-read their objects; particles step.
4. The plugins' `on_post_update` (the terrain plugin pushes bodies out of pads here).
5. Followers, the camera step, lighting, particle visuals, then layout and render.

A slow frame does not stretch one tick: it runs N whole ticks. Hitstop runs none of the motion.

### Rules
- **Never place a visual that follows a moving body from `State` (`s.px`, `s.vx`, ...) or from
  the body's object inside a tick callback (`on_update`, `tick_*`).** Those are the positions
  from BEFORE the step. The drawn body is wherever the step left it.
- **No look-ahead guesses.** `pos + velocity * 1 frame` (the old `VEL_LOOK` in the rope) is
  right only when the step moves exactly one frame of momentum. It is wrong on catch-up frames,
  substeps, collisions, the rope constraint, pad push-outs and hitstop.
- **First choice: let the engine carry it.** `attach_emitter_to`, `attach_light`, `attach_effect`
  and child objects are placed by the engine from the final positions: the player trail, lights,
  the buff aura and shelter domes already do this.
- **Placed by hand: do it in the `PostStep` plugin** (`src/scenes/game/post_step.rs`), installed
  on every run after the terrain plugin. Read the body's object there (`position`, `size`,
  `momentum`), never `State`.
  - `on_post_solve`: anything particles are emitted from this frame (MYSTIC's strand guides),
    because emitters re-read their objects right after it.
  - `on_post_update`: everything else drawn at a body (the rope, air shield, magnet ring).
  - `on_post_camera`: anything placed from the camera (below).
- **Screen-space marks of world things** (off-screen arrows, pops, flashes, anything converted
  world -> screen or sized in screen px) need the camera of THIS frame. Place them in the
  plugin hook `QuartzPlugin::on_post_camera(&mut self, canvas)`: it runs every tick after the
  camera's move (position, zoom, roll, shake, zoom punch all final), before layout, lighting and
  render, so what it moves is drawn the same frame. Convert with `canvas.world_to_drawn_screen`
  (world -> screen) and `canvas.drawn_screen_to_world` (screen -> world, for world things held
  still on screen); size with `camera.drawn_zoom()`, not `camera.zoom`. It also runs on catch-up
  ticks and while paused: placement only, no game logic. Ball Swing's boss and generator
  arrows, comet warnings, second-wind pop, hangar back layer, Omni's aim line and warp overlay
  are placed there (`PostStep::on_post_camera`).
- **Both ends of a link are final.** A rope, tether or beam reads both of its ends after the
  step: a drifting node, a moving boss part or a Serpent segment moves during the step too.
- **A picture is cropped to its quad, not shrunk.** One big shared picture drawn on a smaller
  quad shows its cropped middle, so faded tips are lost and the solid part runs to the quad's
  ends (this made the rope stick out past the ball and the node). Build the picture at the
  drawn size (cached per size bucket) or use a repeating strip effect.

### How to check
- `HEADLESS_ROPE_GAUGE=1 ./target/release/headless --frames 1800` prints how far the rope's axis
  misses the ball and the node centre (worst and mean); it must be 0.
- `HEADLESS_CATCHUP=<every>:<ticks>` (e.g. `20:3`) runs a catch-up frame of several ticks every
  N frames, like a phone's lag frame. Check every new follower with it.
- Two headless runs of one binary diverge after about frame 150, so compare statistics, not
  frame N against frame N.

### Record it in your cortex
So your agents stop repeating this on this game, add the trap once on your machine (from the
workspace root; `.cortex/cortex.ps1` on Windows takes the same arguments):

```bash
./.cortex/cortex.sh -- anti-pattern add \
  --description "Effects placed from pre-step positions misalign: Ball Swing visuals that follow a moving body were set in tick callbacks from State or a one-frame velocity guess, so they trail or lead the drawn body on catch-up frames, substeps, collisions and hitstop" \
  --wrong "In on_update / tick_*: place the rope, shield, ring, beam, tether or emitter guide from s.px/s.vx or the object's position, or project pos + velocity * 1 frame (VEL_LOOK); convert world -> screen with last frame's camera" \
  --correct "Attach to the object (attach_emitter_to / attach_light / attach_effect) so the engine places it, or place it in the PostStep plugin (src/scenes/game/post_step.rs): on_post_solve for emitter sources, on_post_update for the rest, reading the body's final object position; screen marks and anything sized in screen px in on_post_camera (QuartzPlugin::on_post_camera, after the camera's move), converted with canvas.world_to_drawn_screen / drawn_screen_to_world and camera.drawn_zoom(). Prove with HEADLESS_ROPE_GAUGE=1 and HEADLESS_CATCHUP=20:3" \
  --tags "ball_swing, crystalline, physics step, post step, final positions, effects, attachments, rope, tether, VEL_LOOK, lag frame, catch-up, camera, misaligned"

./.cortex/cortex.sh -- anti-pattern add \
  --description "A big shared picture on a smaller quad sticks out past its ends: the engine crops a picture to its quad instead of shrinking it, so faded tips are cut off" \
  --wrong "Build one picture at the longest size and let a smaller quad shrink it (Ball Swing ed8569b, the classic rope's GIF frames)" \
  --correct "Build the picture at the drawn size, cached per size bucket, or draw a repeating strip effect; check a long and a short instance in a headless still before claiming the same look" \
  --tags "ball_swing, picture, quad, crop, shrink, set_image, rope, shared texture"
```

Or paste the same as `[CORTEX-AP: ...]` markers in a chat with an agent; the capture hook commits
them. If your store already holds a note that says otherwise (for example that a velocity
look-ahead is the fix for a rope lagging the ball), retire it with
`cortex anti-pattern supersede <old-id> --by <new-id>`.
