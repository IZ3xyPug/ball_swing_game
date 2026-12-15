# ball_swing_game: instructions for coding agents

A 2D one-button swing game on the Quartz engine, for desktop, Android and the web.
**Before any non-trivial change, read the relevant section of
`docs/AGENT_KNOWLEDGE.md`.** It holds everything earlier sessions learned: the
repo layout, build/test/ship, architecture, the engine and its effects, about 45
traps with their fixes, proven patterns, the PixelLab art pipeline, and open
decisions.

## Layout
- This repo sits INSIDE a checkout of the engine,
  github.com/Artistsyn/synful_quartz (branch `soulslike` as of 2026-12-14). `Cargo.toml` uses path
  dependencies (`../quartz`, `../ramp`). This repo's branch is `revive`.
  `quartz_forge/` next door is another separate repo (branch `synful`).
- An engine change the game needs (a new effect, a new API) is a commit in
  synful_quartz. Push both repos, or the other side cannot build.
- **If the game misbehaves right after pulling synful_quartz, read
  `../ENGINE_CHANGES.md` first.** Every engine change that can alter an existing
  game is logged there with the symptom it causes and the test that confirms it.
  The 2026-10-19 batch, for example, makes right click fire the equipped ability
  (it used to grab), stops Shift/Caps Lock from sticking keys, resizes plugin-set
  images for the window, and stops camera flashes hiding attached effects.

## Commands
- Run: `cargo run --release` (`BSG_PROFILE_SLOT=0` skips the profile screen).
- Test: `cargo test --release`. After engine edits, also run the suites in
  `../wgpu_canvas` and `../quartz`.
- Headless (deterministic, autopilot, no window):
  `cargo build --release --bin headless`, then for example
  `./target/release/headless --boss-kind titan --boss-stasis-down --frames 2400`.
  Add `HEADLESS_SHOT_DIR=<dir> HEADLESS_SHOT_EVERY=20` to save frames, and
  `HEADLESS_IMMORTAL=1` to reach late content. See the knowledge doc for every
  flag.
- Android: `./build_android.sh --no-install` builds `target/release/apk/main.apk`
  (needs cargo-apk, the SDK/NDK variables exported, and `debug.keystore` in this
  folder). Install with `adb -s <serial> install -r target/release/apk/main.apk`.

## Web build (details: `WEB_BUILD.md`)
- `./build_web.sh` writes `target/web/ball_swing/` (serve it) and
  `target/web/ball_swing.zip` (itch.io). Needs `rustup target add
  wasm32-unknown-unknown` and wasm-bindgen-cli at the exact version in
  `Cargo.lock` (`cargo install wasm-bindgen-cli --version <v> --locked`); the
  page comes from `../forge_player/web/`, so the engine must sit at `..`.
- Test: `python3 -I -m http.server 8765 --bind 127.0.0.1 --directory
  target/web/ball_swing`, open it, press Play, read the console.
- itch.io: `../../../tools/butler/butler push target/web/ball_swing.zip
  artistsyn/cat-protocol:html5 --userversion <v>` (creds already set up on
  this Mac). Push only when the user says.
- The web has ONE thread, no `std` clock and no file system. These compile and
  then panic after Play, so native builds and tests never catch them:
  - `std::thread::spawn`/`scope` -> `quartz::background::Background::run(name, work)`
    (and `Background::has_threads()` before splitting work);
  - `std::time::Instant`/`SystemTime` -> `web_time::...`;
  - `std::fs` for saves -> `quartz::kept_files::KeptFiles`.
  The headless driver and tests are native-only and exempt.
- Touch controls: `constants::mobile_controls_enabled()` is true on Android and
  on a web page whose primary pointer is a finger (`page::TouchScreen`), or
  with `BSG_TOUCH=1`. Right half swings, left half fires the ability, each
  finger followed by its id (`scenes/game/touch_input.rs`).

## Working rules
- **Anything drawn at a moving body** (effect, rope, ring, beam, tether, marker) is placed
  from the physics step's final positions, never from `State` or a velocity guess in a tick
  callback. Read `WEB_BUILD.md` "Effects and visuals sit where the physics step left things"
  first, and record its two cortex traps once on your machine.
- Prove before you claim. Use tests for logic, and headless captures for anything
  visual (look at the frames). Say plainly what you did not verify.
- A failed build leaves the OLD binary or APK in place. Check that the artifact
  is newer than your edits before saying it shipped.
- Always `adb -s <serial>`: other Android devices (a VR headset) may be connected.
- Do not commit or push unless asked. Never commit `debug.keystore`,
  `.DS_Store` or `target/`.
- Tuning numbers live in `src/constants.rs` with comments saying WHY (usually a
  measurement). Keep that style.

## The ten traps that cost the most
1. Put sustained forces on `s.vx`/`s.vy`; `cap_momentum_and_write_back` copies
   them to the engine each frame. Size boss forces against ARENA gravity (0.041).
2. `lose_heart` has no invulnerability window and resets the buff. Gate every
   caller (`boss_contact_cooldown`, 45 ticks).
3. Never lock `Arc<Mutex<State>>` while already holding it. It deadlocks, which
   shows up as an ANR on Android, not a panic.
4. Read and clear the buff ONLY through `buff_active()` / `retire_buff()`.
5. `pool_acquire` resets position and momentum only; clear every tag and flag
   yourself. Pooled nodes spawn hidden and animate in, and a hidden node is
   still live.
6. Set any canvas var a scene's `on_enter` reads BEFORE `load_scene`.
7. Effect tints are LINEAR (use `EffectColor::srgb` for picker colours). uv (0,0)
   is the top-left. Fade alpha to 0 before the quad's edge. Feed noise the
   effect's own time, never the global clock.
8. WGSL is validated when the pipeline is created, and a rejected pipeline draws
   nothing and logs nothing. Keep validation or readback tests.
9. A new `Arc<RgbaImage>` every frame is a texture upload every frame. Share
   images, and watch `uploads N/s` in the frame log (it must be 0).
10. The headless bot's deaths do not measure difficulty; use the census. Check
    modes (`MAGNETAR_CHECK`, `TITAN_CHECK`, `WEAVER_CHECK`) exercise what the bot
    can't reach.

## Adding things
- **A shader effect** touches four files:
  1. `wgpu_canvas/src/effect.rs`;
  2. `animated_vfx.wgsl`;
  3. `wgpu_canvas/tests/effect_ids.rs`;
  4. quartz_forge's `object_effect.rs` (parity).

  View it with `EFFECT_LOOK_DUMP=<dir> cargo test --release --test effect_look`
  in wgpu_canvas.
- **A boss**:
  - calibrate its timings against the existing roster;
  - add a `*_CHECK` mode;
  - show outline states on the silhouette;
  - gate contact damage;
  - clear its state on every exit.
- **Art from PixelLab**: record its provenance in `assets/pixellab/SOURCES.md`.

When you learn a new trap or pattern, add it to `docs/AGENT_KNOWLEDGE.md` so the
next session does not relearn it.
