#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Ask hybrid-GPU Windows laptops (NVIDIA Optimus / AMD PowerXpress) to prefer the
// low-memory, low-power integrated GPU over spinning up a discrete GPU driver.
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub static NvOptimusEnablement: u32 = 0;
#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
pub static AmdPowerXpressRequestHighPerformance: u32 = 0;

mod adb;
mod backup;
mod bt_discovery;
mod crypto;
mod db;
mod guest_share;
mod icons;
mod network;
mod platform;
mod server;
mod settings;
mod state;
mod theme;
mod tray;
mod ui;

#[derive(Debug, Clone, PartialEq, Eq)]
struct LaunchArgs {
    capture_dir: Option<std::path::PathBuf>,
    start_background: bool,
    share_paths: Vec<std::path::PathBuf>,
}

fn parse_launch_args(args: &[String]) -> LaunchArgs {
    let mut capture_dir: Option<std::path::PathBuf> = None;
    let mut start_background = false;
    let mut share_paths: Vec<std::path::PathBuf> = Vec::new();
    let mut i = 1;
    let mut after_share = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--capture-dir" && i + 1 < args.len() {
            capture_dir = Some(std::path::PathBuf::from(&args[i + 1]));
            after_share = false;
            i += 2;
        } else if a == "--background" || a == "--tray" {
            start_background = true;
            after_share = false;
            i += 1;
        } else if a == "--share" {
            after_share = true;
            i += 1;
        } else if after_share {
            share_paths.push(std::path::PathBuf::from(a));
            i += 1;
        } else {
            let pb = std::path::PathBuf::from(a);
            if pb.exists() && pb.is_file() {
                share_paths.push(pb);
            }
            i += 1;
        }
    }
    LaunchArgs {
        capture_dir,
        start_background,
        share_paths,
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let launch = parse_launch_args(&args);

    let _single_instance = if launch.capture_dir.is_none() {
        let focus_existing = !launch.start_background && launch.share_paths.is_empty();
        match tray::SingleInstanceGuard::try_acquire(focus_existing) {
            Some(guard) => Some(guard),
            None => {
                if !launch.share_paths.is_empty() {
                    let _ = platform::enqueue_share_paths(&launch.share_paths);
                    tray::signal_existing_share();
                }
                return Ok(());
            }
        }
    } else {
        None
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .thread_stack_size(1024 * 1024)
        .enable_all()
        .build()
        .expect("Failed to start Tokio runtime");

    let (rgba, width, height) = platform::build_app_icon_rgba();
    let icon = egui::IconData { rgba, width, height };
    let capture_dir = launch.capture_dir;
    let start_bg = launch.start_background && capture_dir.is_none();
    let initial_share_paths = launch.share_paths;

    let renderer = match std::env::var("RUSTLINK_RENDERER")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wgpu" | "dx12" => eframe::Renderer::Wgpu,
        "glow" | "gl" => eframe::Renderer::Glow,
        _ => {
            if platform::supports_opengl_2() {
                eframe::Renderer::Glow
            } else {
                eframe::Renderer::Wgpu
            }
        }
    };

    let mut native_options = eframe::NativeOptions {
        renderer,
        viewport: egui::ViewportBuilder::default()
            .with_title("RustLink")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([980.0, 640.0])
            .with_visible(!start_bg)
            .with_icon(icon),
        ..Default::default()
    };
    if renderer == eframe::Renderer::Wgpu {
        // Keep DX12/WARP software rendering calm during window moves and avoid queuing redundant frames.
        native_options.wgpu_options.surface.present_mode = wgpu::PresentMode::Fifo;
        native_options.wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    }

    let res = eframe::run_native(
        "RustLink",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ui::RustLinkApp::new(
                cc,
                rt,
                capture_dir,
                start_bg,
                initial_share_paths,
            )))
        }),
    );
    if let Err(ref err) = res {
        platform::show_error_dialog(
            "RustLink failed to start",
            &format!(
                "Could not initialize the graphics renderer ({renderer:?}).\n\n\
                 Details: {err}\n\n\
                 Try updating your display driver or setting RUSTLINK_RENDERER=wgpu."
            ),
        );
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_args_parses_background_capture_and_share() {
        let a = parse_launch_args(&[
            "rustlink.exe".into(),
            "--background".into(),
        ]);
        assert!(a.start_background);
        assert!(a.capture_dir.is_none());
        assert!(a.share_paths.is_empty());

        let b = parse_launch_args(&[
            "rustlink.exe".into(),
            "--tray".into(),
            "--capture-dir".into(),
            "C:\\caps".into(),
        ]);
        assert!(b.start_background);
        assert_eq!(b.capture_dir, Some(std::path::PathBuf::from("C:\\caps")));

        let c = parse_launch_args(&[
            "rustlink.exe".into(),
            "--share".into(),
            "C:\\a.png".into(),
            "C:\\b.pdf".into(),
        ]);
        assert!(!c.start_background);
        assert_eq!(
            c.share_paths,
            vec![
                std::path::PathBuf::from("C:\\a.png"),
                std::path::PathBuf::from("C:\\b.pdf"),
            ]
        );
    }
}
