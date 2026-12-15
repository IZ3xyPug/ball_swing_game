// ── bin/headless.rs — thin entry point for the window-less sim driver ────────
// Usage: cargo run --bin headless -- --episodes 5 --frames 3600

fn main() {
    if std::env::var("HEADLESS_SCENE_CHANGES").is_ok() {
        let _ = env_logger::try_init();
    }
    if main::headless::SceneChanges::run_from_env() {
        return;
    }
    if let Ok(spec) = std::env::var("HEADLESS_LABEL") {
        main::headless::write_label(&spec);
        return;
    }
    if let Ok(dir) = std::env::var("HEADLESS_SHOP") {
        main::headless::capture_shop(&dir);
        return;
    }
    if let Ok(dir) = std::env::var("HEADLESS_MENU") {
        main::headless::capture_menu(&dir);
        return;
    }
    // Off unless RUST_LOG asks for it, so normal runs stay quiet.
    let _ = env_logger::try_init();

    let mut episodes: u64 = 5;
    let mut frames: u64 = 3600;
    let mut boss_mode = false;
    let mut fall_test = false;
    let mut boss_warp = false;
    let mut weakpoint_check = false;
    let mut stasis_down = false;
    let mut flare_test = false;
    let mut shelter_check = false;
    let mut start_minute: f32 = 0.0;

    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--episodes" | "-e" => {
                if i + 1 < args.len() {
                    episodes = args[i + 1].parse().unwrap_or(5);
                }
                i += 1;
            }
            "--frames" | "-f" => {
                if i + 1 < args.len() {
                    frames = args[i + 1].parse().unwrap_or(3600);
                }
                i += 1;
            }
            "--boss" | "-b" => {
                boss_mode = true;
            }
            "--boss-warp" => {
                boss_mode = true;
                boss_warp = true;
            }
            "--boss-weakpoint-check" => {
                boss_mode = true;
                boss_warp = true;
                weakpoint_check = true;
            }
            "--boss-stasis-down" => {
                boss_mode = true;
                boss_warp = true;
                stasis_down = true;
            }
            // Pin the roster to one boss, so a fight can actually be exercised
            // headlessly instead of whichever one the rush happens to reach.
            // Without it the Serpent was only ever verified by playing it.
            "--boss-kind" => {
                boss_mode = true;
                boss_warp = true;
                if i + 1 < args.len() {
                    let name = args[i + 1].to_ascii_lowercase();
                    if let Err(known) = main::headless::pin_boss(&name) {
                        eprintln!("unknown boss `{name}`; known: {}", known.join(", "));
                        return;
                    }
                }
                i += 1;
            }
            "--at-minute" => {
                if i + 1 < args.len() {
                    start_minute = args[i + 1].parse().unwrap_or(0.0);
                }
                i += 1;
            }
            "--flare-test" => {
                flare_test = true;
            }
            "--flare-shelter-check" => {
                shelter_check = true;
            }
            "--fall-test" => {
                fall_test = true;
            }
            "--help" | "-h" => {
                println!("headless [--episodes N] [--frames N] [--boss] [--boss-warp] [--boss-kind NAME] [--boss-stasis-down] [--boss-weakpoint-check] [--fall-test] [--flare-test] [--flare-shelter-check] [--at-minute N]");
                println!("  --boss-kind one of: {}", main::headless::boss_slugs().join(", "));
                return;
            }
            _ => {}
        }
        i += 1;
    }

    let agg = main::headless::run(episodes, frames, boss_mode, fall_test, boss_warp, weakpoint_check, stasis_down, flare_test, shelter_check, start_minute);

    println!("\n=== HEADLESS SUMMARY ===");
    println!(
        "episodes={} panics={} deaths={} space_entries={} boss_entries={} boss_kills={} max_zone={}",
        agg.episodes, agg.panics, agg.deaths, agg.space_entries, agg.boss_entries, agg.boss_kills, agg.max_zone
    );
    println!(
        "buff_desync_frames={}  (frames where player_buff outlived buff_timer; must be 0)",
        agg.buff_desync_frames
    );
    println!(
        "avg_dist={:.0} best_dist={:.0} avg_max_speed={:.1}",
        agg.avg_dist, agg.best_dist, agg.avg_max_speed
    );
    println!(
        "total_frames={} total_hooks_grabbed={} total_coins={}",
        agg.total_frames, agg.total_hooks_grabbed, agg.total_coins
    );
    println!(
        "total_hearts_lost={} final_hearts_sum={} weakpoint_hits={}",
        agg.total_hearts_lost, agg.final_hearts_sum, agg.weakpoint_hits
    );
    println!("death_scene_histogram={:?}", agg.death_scene_histogram);
    let starve_pct = if agg.airborne_frames > 0 {
        100.0 * agg.starved_frames as f64 / agg.airborne_frames as f64
    } else {
        0.0
    };
    println!(
        "starved_frames={}/{} ({:.1}% of airborne)  worst_starve_streak={} frames",
        agg.starved_frames, agg.airborne_frames, starve_pct, agg.worst_starve_streak
    );
    println!(
        "flares_fired={} flare_hearts_lost={} flare_saves={} flares_without_shelter={}",
        agg.flares_fired, agg.flare_hearts_lost, agg.flare_saves, agg.flares_without_shelter
    );
    if agg.flares_fired > 0 {
        println!(
            "nearest_shelter_at_flare avg={:.0} px worst={:.0} px",
            agg.shelter_dx_sum / agg.flares_fired as f32, agg.shelter_dx_worst
        );
    }
    println!(
        "worst_frontier_overshoot={:.0} px (GEN_AHEAD={:.0})  frontier_repairs={}",
        agg.worst_frontier_overshoot,
        main::constants_gen_ahead(),
        agg.frontier_repairs
    );
    let c = agg.census;
    println!(
        "census hooks={} pads={} spinners={} gwells={} turrets={} highAst={} driftAst={}",
        c.hooks, c.pads, c.spinners, c.gwells, c.turrets, c.high_asteroids, c.drift_asteroids
    );
}
