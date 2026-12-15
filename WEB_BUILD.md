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
