//! `HEADLESS_SCENE_CHANGES=<file>`: every full scene change a player makes, timed frame by frame.
//!
//! From the profile screen: pick a profile (profile -> menu), the shop pan and back, settings
//! and back, achievements and back, PLAY (menu -> run), a death, RETRY (death screen -> run), a
//! second death and MENU (death screen -> menu). Every frame is ticked, laid out and drawn
//! through the real renderer (at `HEADLESS_SHOT_W`, else full size), and one line is written:
//! frame, the last change made, the scene, tick / draw-list / render ms, and what the frame
//! made on the GPU: image uploads, new textures, new pipelines and the largest uploaded sizes.
//! A `[frame] n` log line before each tick ties the background jobs' log (`RUST_LOG=info`,
//! with `QUARTZ_WEB_PATHS=1` for the web path) to the frame that ran them.

use std::io::Write;

use quartz::{Action, Canvas};
use ramp::prism;
use prism::drawable::SizedTree;
use prism::event::{Event, KeyboardEvent, KeyboardState, Key, Modifiers, NamedKey, OnEvent, TickEvent};

/// One change a player makes, in the order the script makes them.
#[derive(Clone, Copy, Debug)]
enum Change {
    ProfileToMenu,
    OpenShop,
    CloseShop,
    Settings,
    SettingsBack,
    Achievements,
    AchievementsBack,
    PlayDropdown,
    PlayChoose,
    HoldStart,
    Die,
    Retry,
    HoldStartAgain,
    DieAgain,
    ToMenu,
}

/// The GPU counters one frame is read against.
#[derive(Clone, Copy, Default)]
struct GpuCount {
    uploads: u64,
    textures: usize,
    pipelines: usize,
}

/// What one frame cost and made.
struct FrameCost {
    tick_ms: f64,
    list_ms: f64,
    render_ms: f64,
    made: GpuCount,
    churn: Vec<((u32, u32), u32)>,
}

pub struct SceneChanges {
    file: std::io::LineWriter<std::fs::File>,
    screen: (f32, f32),
    script: Vec<Change>,
    next: usize,
    last: Option<Change>,
    /// The frame the next change may be made on (the one before it has settled by then).
    due: u64,
    gpu: GpuCount,
}

impl SceneChanges {
    /// Frames each change is given to settle before the next.
    const SETTLE: u64 = 150;
    const SCRIPT: [Change; 15] = [
        Change::ProfileToMenu, Change::OpenShop, Change::CloseShop, Change::Settings, Change::SettingsBack,
        Change::Achievements, Change::AchievementsBack, Change::PlayDropdown, Change::PlayChoose,
        Change::HoldStart, Change::Die, Change::Retry, Change::HoldStartAgain, Change::DieAgain, Change::ToMenu,
    ];

    /// Runs the script when `HEADLESS_SCENE_CHANGES` names a file; false when it does not.
    pub fn run_from_env() -> bool {
        let Ok(path) = std::env::var("HEADLESS_SCENE_CHANGES") else { return false };
        let Ok(file) = std::fs::File::create(&path) else {
            log::error!("[scene_changes] cannot write {path}");
            return true;
        };
        let width = std::env::var("HEADLESS_SHOT_W").ok().and_then(|v| v.parse::<f32>().ok());
        let screen = width.map_or((crate::constants::VW, crate::constants::VH), |w| (w, (w * 9.0 / 16.0).round()));
        let mut changes = Self { file: std::io::LineWriter::new(file), screen, script: Self::SCRIPT.to_vec(), next: 0, last: None, due: 30, gpu: GpuCount::default() };
        changes.run();
        true
    }

    fn run(&mut self) {
        let (mut ctx, _recv) = prism::Context::new();
        quartz::set_bold_titles(true);
        let mut canvas = super::build_canvas(&mut ctx, 0.0);
        log::info!("[scene_changes] canvas built");
        crate::menu::push_menu_press_handler(&mut canvas);
        crate::scenes::game::build_scene::register_pause_ui_handlers(&mut canvas);
        canvas.load_scene("profile");
        log::info!("[scene_changes] profile loaded");
        let sized = SizedTree::default();
        self.line(format_args!("frame change scene tick_ms list_ms render_ms uploads new_textures new_pipelines churn"));
        let mut frame = 0u64;
        while self.next < self.script.len() || frame < self.due {
            if frame + 1 == self.due {
                Self::write_order(&canvas, frame);
            }
            if frame >= self.due && self.next < self.script.len() {
                let change = self.script[self.next];
                if self.make(change, &mut ctx, &mut canvas, &sized) {
                    self.last = Some(change);
                    self.next += 1;
                    let settle = if self.next == self.script.len() { 2 * Self::SETTLE } else { Self::SETTLE };
                    self.due = frame + settle;
                }
            }
            log::info!("[frame] {frame}");
            let cost = self.frame(&mut ctx, &mut canvas, &sized);
            self.write(frame, &canvas, &cost);
            frame += 1;
            if frame > 20_000 {
                log::error!("[scene_changes] stuck before {:?}", self.script.get(self.next));
                break;
            }
        }
        let _ = self.file.flush();
    }

    /// Makes `change` now, or reports false while the game cannot take it yet.
    fn make(&self, change: Change, ctx: &mut prism::Context, canvas: &mut Canvas, sized: &SizedTree) -> bool {
        let custom = |canvas: &mut Canvas, name: &str| canvas.run(Action::Custom { name: name.into() });
        match change {
            Change::ProfileToMenu => {
                // A player who has played the tutorial: its run is not the menu.
                crate::profile::select_profile(0);
                if let Ok(mut profile) = crate::profile::profile().lock() {
                    profile.tutorial_done = true;
                }
                crate::profile::save_profile();
                crate::menu::select_profile_and_continue(canvas, 0);
            }
            Change::OpenShop => custom(canvas, "goto_shop"),
            Change::CloseShop => custom(canvas, "shop_back"),
            Change::Settings => custom(canvas, "goto_menu_settings"),
            Change::SettingsBack => custom(canvas, "ms_back"),
            Change::Achievements => custom(canvas, "goto_achievements"),
            Change::AchievementsBack => custom(canvas, "ach_back"),
            Change::PlayDropdown | Change::PlayChoose => custom(canvas, "goto_game"),
            Change::HoldStart | Change::HoldStartAgain => {
                if !canvas.is_scene("game") { return false; }
                Self::key(ctx, canvas, sized, NamedKey::Space, KeyboardState::Pressed);
            }
            Change::Die | Change::DieAgain => {
                Self::key(ctx, canvas, sized, NamedKey::Space, KeyboardState::Released);
                canvas.set_var("debug_immortal", false);
                if let Some(run) = crate::scenes::game::build_scene::run_state().lock().ok().and_then(|slot| slot.as_ref().cloned()) {
                    if let Ok(mut state) = run.lock() {
                        state.hearts = 0;
                        state.free_respawns_left = 0;
                    }
                }
            }
            Change::Retry | Change::ToMenu => {
                if !canvas.get_bool("death_screen") || canvas.get_i32("death_t") < 120 { return false; }
                let key = if matches!(change, Change::Retry) { NamedKey::Space } else { NamedKey::Escape };
                Self::key(ctx, canvas, sized, key, KeyboardState::Released);
                Self::key(ctx, canvas, sized, key, KeyboardState::Pressed);
                Self::key(ctx, canvas, sized, key, KeyboardState::Released);
            }
        }
        true
    }

    fn key(ctx: &mut prism::Context, canvas: &mut Canvas, sized: &SizedTree, key: NamedKey, state: KeyboardState) {
        let event = KeyboardEvent { key: Key::Named(key), state, modifiers: Modifiers::none() };
        OnEvent::on_event(canvas, ctx, sized, Box::new(event) as Box<dyn Event>);
    }

    /// One frame as the window runs it: tick, lay out, draw.
    fn frame(&mut self, ctx: &mut prism::Context, canvas: &mut Canvas, sized: &SizedTree) -> FrameCost {
        let tick_start = std::time::Instant::now();
        OnEvent::on_event(canvas, ctx, sized, Box::new(TickEvent) as Box<dyn Event>);
        let tick_ms = tick_start.elapsed().as_secs_f64() * 1000.0;
        let (list_ms, render_ms) = super::FrameLog::render_at(canvas, self.screen);
        let now = Self::gpu_now();
        let made = GpuCount {
            uploads: now.uploads.saturating_sub(self.gpu.uploads),
            textures: now.textures.saturating_sub(self.gpu.textures),
            pipelines: now.pipelines.saturating_sub(self.gpu.pipelines),
        };
        self.gpu = now;
        let mut churn = super::RENDERER.with(|cell| cell.borrow_mut().as_mut().map(|renderer| renderer.take_image_churn(256)).unwrap_or_default());
        churn.sort_by_key(|((w, h), _)| std::cmp::Reverse(u64::from(*w) * u64::from(*h)));
        FrameCost { tick_ms, list_ms, render_ms, made, churn }
    }

    fn gpu_now() -> GpuCount {
        super::RENDERER.with(|cell| {
            cell.borrow().as_ref().map_or(GpuCount::default(), |renderer| {
                let alive = renderer.gpu_objects();
                GpuCount { uploads: renderer.image_uploads(), textures: alive.textures, pipelines: alive.pipelines }
            })
        })
    }

    fn write(&mut self, frame: u64, canvas: &Canvas, cost: &FrameCost) {
        let change = self.last.map_or_else(|| "-".to_string(), |change| format!("{change:?}"));
        let scene = canvas.active_scene().unwrap_or("-").to_string();
        let megabytes = cost.churn.iter().map(|((w, h), count)| f64::from(*w) * f64::from(*h) * 4.0 * f64::from(*count)).sum::<f64>() / 1e6;
        let churn: Vec<String> = cost.churn.iter().take(4).map(|((w, h), count)| format!("{w}x{h}*{count}")).collect();
        let churn = if churn.is_empty() { "-".to_string() } else { churn.join(",") };
        self.line(format_args!("{frame} {change} {scene} {:.3} {:.3} {:.3} {} {} {} {megabytes:.1}MB:{churn}",
            cost.tick_ms, cost.list_ms, cost.render_ms, cost.made.uploads, cost.made.textures, cost.made.pipelines));
    }

    /// `HEADLESS_ORDER=<file>`: appends what draws over the world's top layers as each change
    /// settles: every object on layer 100 or above in draw order (its drawn layer, whether it is
    /// shown, drawn without zoom, glows), and how many the engine draws in the screen plane.
    fn write_order(canvas: &Canvas, frame: u64) {
        use prism::drawable::Component;
        let Ok(path) = std::env::var("HEADLESS_ORDER") else { return };
        let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
        let mut drawn: Vec<(i32, usize, String)> = canvas.object_names().iter().enumerate().filter_map(|(index, name)| {
            let body = canvas.get_game_object(name)?;
            let pinned = body.screen_pin.is_some() || body.ignore_zoom;
            let layer = if pinned { body.layer } else { body.layer.min(899) };
            let glows = body.visible && (body.mega_fx.is_some() || body.overlay_fx_for_test().is_some() || body.glow.is_some());
            (layer >= 100).then(|| (layer, index, format!("{layer} {} {name} shown={} pinned={pinned} glows={glows}", body.layer, body.visible)))
        }).collect();
        drawn.sort_by_key(|(layer, index, _)| (*layer, *index));
        let scene = canvas.active_scene().unwrap_or("-");
        let _ = writeln!(file, "## frame {frame} scene {scene} screen_children {}", canvas.screen_children());
        for (_, _, text) in drawn {
            let _ = writeln!(file, "{text}");
        }
    }

    fn line(&mut self, text: std::fmt::Arguments) {
        if writeln!(self.file, "{text}").is_err() {
            log::error!("[scene_changes] write failed");
        }
    }
}
