use std::path::PathBuf;
use surfsup::app::SurfApp;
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

    log::info!("Starting surfsup (levels dir: {})", levels_dir.display());

    let event_loop = EventLoop::new().expect("Failed to create winit EventLoop");
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = SurfApp::new(levels_dir);
    event_loop
        .run_app(&mut app)
        .expect("Application event loop failed");
}
