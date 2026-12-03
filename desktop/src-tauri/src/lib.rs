use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use sub_proxy_server::config::AppConfig;
use sub_proxy_server::{start_embedded_server, EmbeddedServerHandle};
use tauri::image::Image;
use tauri::menu::{CheckMenuItemBuilder, Menu, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Mutex as AsyncMutex;

const MENU_STATUS: &str = "status";
const MENU_OPEN_CONSOLE: &str = "open_console";
const MENU_OPEN_BROWSER: &str = "open_browser";
const MENU_OPEN_DATA_DIR: &str = "open_data_dir";
const MENU_LAUNCH_AT_LOGIN: &str = "launch_at_login";
const MENU_QUIT: &str = "quit";

struct DesktopRuntime {
    server: AsyncMutex<Option<EmbeddedServerHandle>>,
    admin_url: RwLock<Option<String>>,
    admin_addr: RwLock<Option<SocketAddr>>,
    data_dir: RwLock<PathBuf>,
    exiting: AtomicBool,
    shutdown_started: AtomicBool,
    shutdown_complete: AtomicBool,
}

impl DesktopRuntime {
    fn new(initial_data_dir: PathBuf) -> Self {
        Self {
            server: AsyncMutex::new(None),
            admin_url: RwLock::new(None),
            admin_addr: RwLock::new(None),
            data_dir: RwLock::new(initial_data_dir),
            exiting: AtomicBool::new(false),
            shutdown_started: AtomicBool::new(false),
            shutdown_complete: AtomicBool::new(false),
        }
    }

    fn admin_url(&self) -> Option<String> {
        self.admin_url.read().ok().and_then(|g| g.clone())
    }

    fn data_dir(&self) -> PathBuf {
        self.data_dir
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| PathBuf::from("./data"))
    }

    fn is_exiting(&self) -> bool {
        self.exiting.load(Ordering::SeqCst)
    }

    fn is_shutdown_complete(&self) -> bool {
        self.shutdown_complete.load(Ordering::SeqCst)
    }

    async fn shutdown_once(&self) {
        self.exiting.store(true, Ordering::SeqCst);
        if self
            .shutdown_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            // Another path already initiated shutdown; wait briefly for it to complete.
            for _ in 0..50 {
                if self.shutdown_complete.load(Ordering::SeqCst) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            return;
        }

        let maybe_handle = {
            let mut guard = self.server.lock().await;
            guard.take()
        };

        if let Some(handle) = maybe_handle {
            tracing::info!("Shutting down embedded Porvel server and Mihomo core...");
            match tokio::time::timeout(Duration::from_secs(8), handle.shutdown()).await {
                Ok(Ok(())) => {
                    tracing::info!("Embedded Porvel server stopped cleanly");
                }
                Ok(Err(err)) => {
                    tracing::warn!(error = %err, "Embedded Porvel server shutdown reported error");
                }
                Err(_) => {
                    tracing::warn!("Embedded Porvel server shutdown timed out after 8s");
                }
            }
        }

        self.shutdown_complete.store(true, Ordering::SeqCst);
    }
}

fn locate_bundled_mihomo() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;

    #[cfg(target_os = "windows")]
    let candidates = [
        "mihomo.exe",
        "mihomo-x86_64-pc-windows-msvc.exe",
        "mihomo-aarch64-pc-windows-msvc.exe",
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates = [
        "mihomo",
        "mihomo-aarch64-apple-darwin",
        "mihomo-x86_64-apple-darwin",
        "mihomo-x86_64-unknown-linux-gnu",
        "mihomo-aarch64-unknown-linux-gnu",
    ];

    for name in candidates {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn load_tray_icon() -> tauri::Result<Image<'static>> {
    #[cfg(target_os = "macos")]
    {
        Image::from_bytes(include_bytes!("../icons/tray-icon.png"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Image::from_bytes(include_bytes!("../icons/32x32.png"))
    }
}

fn trigger_graceful_exit(app: AppHandle, runtime: Arc<DesktopRuntime>) {
    runtime.exiting.store(true, Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        runtime.shutdown_once().await;
        app.exit(0);
    });
}

fn spawn_signal_watcher(app: AppHandle, runtime: Arc<DesktopRuntime>) {
    tauri::async_runtime::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut sigterm = match signal(SignalKind::terminate()) {
                Ok(s) => Some(s),
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to install SIGTERM handler");
                    None
                }
            };
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("Received SIGINT, shutting down Porvel Desktop...");
                }
                _ = async {
                    if let Some(ref mut s) = sigterm {
                        s.recv().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => {
                    tracing::info!("Received SIGTERM, shutting down Porvel Desktop...");
                }
            }
        }
        #[cfg(not(unix))]
        {
            if tokio::signal::ctrl_c().await.is_ok() {
                tracing::info!("Received Ctrl+C, shutting down Porvel Desktop...");
            }
        }

        runtime.shutdown_once().await;
        app.exit(0);
        // Safety fallback in case the native UI event loop does not unwind on signal exit
        tokio::time::sleep(Duration::from_secs(2)).await;
        std::process::exit(0);
    });
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

pub fn run() {
    init_tracing();

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ));

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main_window(app);
        }));
    }

    let app = builder
        .setup(|app| {
            let default_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("./data"));
            let bundled_mihomo = locate_bundled_mihomo();

            tracing::info!(
                default_data_dir = %default_data_dir.display(),
                bundled_mihomo = ?bundled_mihomo,
                "Initializing Porvel Desktop"
            );

            let runtime = Arc::new(DesktopRuntime::new(default_data_dir.clone()));
            app.manage(runtime.clone());

            // Build system tray / menu bar menu
            let status_item = MenuItemBuilder::with_id(MENU_STATUS, "Porvel · Starting…")
                .enabled(false)
                .build(app)?;
            let open_console_item =
                MenuItemBuilder::with_id(MENU_OPEN_CONSOLE, "Open Porvel Console").build(app)?;
            let open_browser_item =
                MenuItemBuilder::with_id(MENU_OPEN_BROWSER, "Open in Browser").build(app)?;
            let open_data_dir_item =
                MenuItemBuilder::with_id(MENU_OPEN_DATA_DIR, "Open Data Folder").build(app)?;

            let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
            let launch_at_login_item =
                CheckMenuItemBuilder::with_id(MENU_LAUNCH_AT_LOGIN, "Launch at Login")
                    .checked(autostart_enabled)
                    .build(app)?;

            let sep_top = PredefinedMenuItem::separator(app)?;
            let sep_bottom = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItemBuilder::with_id(MENU_QUIT, "Quit Porvel").build(app)?;

            let tray_menu = Menu::with_items(
                app,
                &[
                    &status_item,
                    &sep_top,
                    &open_console_item,
                    &open_browser_item,
                    &open_data_dir_item,
                    &launch_at_login_item,
                    &sep_bottom,
                    &quit_item,
                ],
            )?;

            let tray_icon = load_tray_icon()?;
            let mut tray_builder = TrayIconBuilder::with_id("porvel-tray")
                .icon(tray_icon)
                .tooltip("Porvel — Proxy Pool Gateway")
                .menu(&tray_menu)
                .show_menu_on_left_click(false);

            #[cfg(target_os = "macos")]
            {
                tray_builder = tray_builder.icon_as_template(true);
            }

            let launch_item_for_events = launch_at_login_item.clone();
            tray_builder
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        focus_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    MENU_OPEN_CONSOLE => {
                        focus_main_window(app);
                    }
                    MENU_OPEN_BROWSER => {
                        let rt = app.state::<Arc<DesktopRuntime>>();
                        if let Some(url) = rt.admin_url() {
                            if let Err(err) = app.opener().open_url(&url, None::<&str>) {
                                tracing::warn!(error = %err, url = %url, "Failed to open browser");
                            }
                        }
                    }
                    MENU_OPEN_DATA_DIR => {
                        let rt = app.state::<Arc<DesktopRuntime>>();
                        let dir = rt.data_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        if let Err(err) = app
                            .opener()
                            .open_path(dir.to_string_lossy().as_ref(), None::<&str>)
                        {
                            tracing::warn!(error = %err, dir = %dir.display(), "Failed to open data folder");
                        }
                    }
                    MENU_LAUNCH_AT_LOGIN => {
                        let autolaunch = app.autolaunch();
                        let currently_enabled = autolaunch.is_enabled().unwrap_or(false);
                        let res = if currently_enabled {
                            autolaunch.disable()
                        } else {
                            autolaunch.enable()
                        };
                        match res {
                            Ok(()) => {
                                let now_enabled =
                                    autolaunch.is_enabled().unwrap_or(!currently_enabled);
                                let _ = launch_item_for_events.set_checked(now_enabled);
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "Failed to toggle Launch at Login");
                                let _ = launch_item_for_events.set_checked(currently_enabled);
                            }
                        }
                    }
                    MENU_QUIT => {
                        let rt = app.state::<Arc<DesktopRuntime>>().inner().clone();
                        trigger_graceful_exit(app.clone(), rt);
                    }
                    _ => {}
                })
                .build(app)?;

            // Install SIGINT/SIGTERM watcher so CLI/OS termination cleanly stops Mihomo
            spawn_signal_watcher(app.handle().clone(), runtime.clone());

            // Boot embedded Porvel backend on Tokio runtime and navigate main window once ready
            let app_handle = app.handle().clone();
            let rt_for_boot = runtime.clone();
            let status_for_boot = status_item.clone();

            tauri::async_runtime::spawn(async move {
                let cfg = AppConfig::for_desktop(default_data_dir, bundled_mihomo);
                let active_data_dir = cfg.data_dir.clone();
                if let Ok(mut guard) = rt_for_boot.data_dir.write() {
                    *guard = active_data_dir.clone();
                }

                match start_embedded_server(cfg).await {
                    Ok(handle) => {
                        let admin_addr = handle.admin_addr;
                        let ext_addr = handle.ext_addr;
                        let admin_url = format!("http://127.0.0.1:{}", admin_addr.port());

                        if let Ok(mut guard) = rt_for_boot.admin_addr.write() {
                            *guard = Some(admin_addr);
                        }
                        if let Ok(mut guard) = rt_for_boot.admin_url.write() {
                            *guard = Some(admin_url.clone());
                        }

                        // If shutdown was already requested while booting, shut down immediately.
                        if rt_for_boot.is_exiting() {
                            let _ = handle.shutdown().await;
                            rt_for_boot.shutdown_complete.store(true, Ordering::SeqCst);
                            return;
                        }

                        {
                            let mut guard = rt_for_boot.server.lock().await;
                            *guard = Some(handle);
                        }

                        let status_text =
                            format!("Porvel · Running (127.0.0.1:{})", admin_addr.port());
                        let _ = status_for_boot.set_text(&status_text);

                        tracing::info!(
                            admin_url = %admin_url,
                            ext_addr = %ext_addr,
                            data_dir = %active_data_dir.display(),
                            "Porvel Desktop embedded server ready"
                        );

                        if let Some(window) = app_handle.get_webview_window("main") {
                            match tauri::Url::parse(&admin_url) {
                                Ok(parsed) => {
                                    if let Err(err) = window.navigate(parsed) {
                                        tracing::error!(error = %err, "Failed to navigate main window");
                                    }
                                }
                                Err(err) => {
                                    tracing::error!(error = %err, "Invalid admin URL");
                                }
                            }
                        }
                    }
                    Err(err) => {
                        let msg = format!("{:#}", err);
                        tracing::error!(error = %msg, "Failed to start embedded Porvel server");
                        let _ = status_for_boot.set_text("Porvel · Startup Failed");
                        if let Some(window) = app_handle.get_webview_window("main") {
                            if let Ok(escaped) = serde_json::to_string(&msg) {
                                let _ = window.eval(&format!(
                                    "window.__PORVEL_BOOT_ERROR__ && window.__PORVEL_BOOT_ERROR__({});",
                                    escaped
                                ));
                            }
                        }
                    }
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    let rt = window.app_handle().state::<Arc<DesktopRuntime>>();
                    if !rt.is_exiting() {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Porvel Desktop application");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            if !has_visible_windows {
                focus_main_window(app_handle);
            }
        }
        RunEvent::ExitRequested { api, .. } => {
            let rt = app_handle.state::<Arc<DesktopRuntime>>().inner().clone();
            if !rt.is_shutdown_complete() {
                api.prevent_exit();
                trigger_graceful_exit(app_handle.clone(), rt);
            }
        }
        RunEvent::Exit => {
            let rt = app_handle.state::<Arc<DesktopRuntime>>().inner().clone();
            if !rt.is_shutdown_complete() {
                tauri::async_runtime::block_on(rt.shutdown_once());
            }
        }
        _ => {}
    });
}
