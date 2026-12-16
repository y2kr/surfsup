use std::path::PathBuf;
use surfsup::app::SurfApp;
use surfsup::config::GameConfig;
use surfsup::level::importer::{import_gamebanana_url, import_local_file};
use winit::event_loop::{ControlFlow, EventLoop};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let levels_dir = {
        let cwd_levels = PathBuf::from("levels");
        if cwd_levels.is_dir() {
            cwd_levels
        } else if let Ok(exe) = std::env::current_exe() {
            exe.parent()
                .map(|p| p.join("levels"))
                .filter(|p| p.is_dir())
                .unwrap_or(cwd_levels)
        } else {
            cwd_levels
        }
    };

    // Optional headless CLI importer: `surfsup --import <path-or-gamebanana-url> ...`
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("--import") {
        let config = GameConfig::load(&GameConfig::default_path());
        for target in &args[1..] {
            let res = if target.starts_with("http://") || target.starts_with("https://") {
                import_gamebanana_url(target, &levels_dir, config.css_path.as_deref())
            } else {
                import_local_file(
                    std::path::Path::new(target),
                    &levels_dir,
                    config.css_path.as_deref(),
                )
            };
            match res {
                Ok(r) => {
                    println!(
                        "Translated '{}' -> {} ({} stages, {} bonuses, css_mounted={}, vpk={}, pak={}, procedural={})",
                        r.manifest.name,
                        r.srff_path.display(),
                        r.manifest.stage_count,
                        r.manifest.bonus_count,
                        r.manifest.provenance.css_mounted,
                        r.manifest.provenance.materials_from_vpk,
                        r.manifest.provenance.materials_from_pak,
                        r.manifest.provenance.materials_procedural,
                    );
                }
                Err(e) => {
                    eprintln!("Import failed for '{target}': {e}");
                    std::process::exit(1);
                }
            }
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("--rezone") {
        for target in &args[1..] {
            let p = std::path::Path::new(target);
            match surfsup::level::srff::load_srff_level(p) {
                Ok(level) => {
                    let zones = surfsup::level::zones::lookup_community_zones(
                        &level.id,
                        level.spawn,
                        &level.teleport_dests,
                        &level.triggers,
                    )
                    .unwrap_or_else(|| {
                        surfsup::level::zones::infer_zones_from_bsp(
                            level.spawn,
                            &level.teleport_dests,
                            &level.triggers,
                        )
                    });
                    if let Err(e) = surfsup::level::srff::update_srff_zones(p, &zones) {
                        eprintln!("Failed to update zones in {}: {e}", p.display());
                        std::process::exit(1);
                    }
                    println!(
                        "Re-zoned {} -> {:?}, {} stages, {} bonuses, {} finish zone(s)",
                        p.display(),
                        zones.map_type,
                        zones.stages.len(),
                        zones.bonuses.len(),
                        zones.finish_zones.len(),
                    );
                }
                Err(e) => {
                    eprintln!("Failed to load {}: {e}", p.display());
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    log::info!("Starting surfsup (levels dir: {})", levels_dir.display());

    let event_loop = EventLoop::new().expect("Failed to create winit EventLoop");
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = SurfApp::new(levels_dir);
    event_loop
        .run_app(&mut app)
        .expect("Application event loop failed");
}
