use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use toonamora::CoreConfig;
use tauri::{Manager, RunEvent};
use tokio::sync::oneshot;

#[cfg(not(target_os = "android"))]
mod tunnel;

struct ServerState {
    shutdown: Mutex<Option<oneshot::Sender<()>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Fixed loopback port so the webview origin (and its localStorage) survives
/// restarts. Port 0 is used only when this one cannot be bound.
const PREFERRED_PORT: u16 = 47821;

async fn bind_loopback(port: u16) -> std::io::Result<tokio::net::TcpListener> {
    match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => Ok(listener),
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await,
    }
}

/// The built frontend lives next to `src-tauri` during development and in
/// `$RESOURCE/dist` after bundling. Keep both paths working.
fn resolve_dist_dir(app: &tauri::AppHandle) -> PathBuf {
    if let Ok(resource) = app
        .path()
        .resolve("dist", tauri::path::BaseDirectory::Resource)
    {
        if resource.join("index.html").is_file() {
            return resource;
        }
    }
    // Portable Windows builds ship `dist` next to the executable.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("dist");
            if candidate.join("index.html").is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|frontend| frontend.join("dist"))
        .unwrap_or_else(|| PathBuf::from("dist"))
}

/// Android (and bundled desktop builds) keep the frontend inside the app
/// binary, unreachable through `tokio::fs`. Expose the embedded files lazily
/// through the Tauri asset resolver so startup only decompresses the files
/// the loopback server and WebView actually request.
fn embedded_assets(app: &tauri::AppHandle) -> toonamora::util::AssetProvider {
    let resolver = app.asset_resolver();
    // Hanya kumpulkan nama berkas (tanpa dekompresi) supaya lookup tetap
    // exact. `AssetResolver::get` punya fallback ke `index.html` untuk path
    // yang tidak ada, padahal server harus bisa membedakan aset hilang dari
    // rute SPA.
    let paths: HashSet<String> = resolver
        .iter()
        .map(|(path, _)| path.trim_start_matches('/').to_string())
        .collect();
    let app = app.clone();
    Arc::new(move |path: &str| {
        let path = path.trim_start_matches('/');
        if !paths.contains(path) {
            return None;
        }
        app.asset_resolver()
            .get(path.to_string())
            .map(|asset| asset.bytes)
    })
}

#[cfg(not(target_os = "android"))]
fn seed_only_requested() -> bool {
    std::env::var_os("TOONAMORA_SEED_ONLY").is_some()
        || std::env::args().any(|arg| arg == "--seed-only")
}

fn start_core(app: &tauri::App) -> Result<u16, String> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|err| format!("gagal menentukan folder data: {err}"))?;
    let dist_dir = resolve_dist_dir(app.handle());
    let assets = embedded_assets(app.handle());
    // Android recreates the activity after the task is swiped. The new
    // activity cannot rebuild the Tauri window, so Kotlin reads this file and
    // attaches a plain WebView to the still-running core instead.
    #[cfg(target_os = "android")]
    let port_file = data_dir.join("core.port");
    #[cfg(target_os = "android")]
    let token_file = data_dir.join("core.token");

    let config = CoreConfig {
        base_dir: Some(data_dir),
        dist_dir: Some(dist_dir),
        assets: Some(assets),
        app_version: Some(app.package_info().version.to_string()),
        app_only: true,
        ..Default::default()
    };
    toonamora::init(config)?;

    // The recreated Android activity has no Tauri window, so its fallback
    // WebView reads the per-launch bootstrap token from app-private storage.
    #[cfg(target_os = "android")]
    if let Some(token) = toonamora::app_token() {
        let _ = std::fs::write(&token_file, token);
    }

    let (port_tx, port_rx) = mpsc::sync_channel::<Result<u16, String>>(1);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

    let thread = std::thread::Builder::new()
        .name("toonamora-core".to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(err) => {
                    let _ = port_tx.send(Err(format!("gagal membuat runtime: {err}")));
                    return;
                }
            };

            runtime.block_on(async move {
                toonamora::start_background_tasks();

                // A stable origin keeps WebView localStorage (bookmarks,
                // history, theme) alive between launches. Fall back to a
                // random port only when the preferred one is taken.
                let listener = match bind_loopback(PREFERRED_PORT).await {
                    Ok(listener) => listener,
                    Err(err) => {
                        let _ = port_tx.send(Err(format!("gagal bind loopback: {err}")));
                        return;
                    }
                };
                let port = match listener.local_addr() {
                    Ok(addr) => addr.port(),
                    Err(err) => {
                        let _ = port_tx.send(Err(format!("gagal membaca port: {err}")));
                        return;
                    }
                };
                #[cfg(target_os = "android")]
                let _ = std::fs::write(&port_file, port.to_string());
                let _ = port_tx.send(Ok(port));

                // The core is also a tunnel origin. Cloudflare ingress points
                // at http://127.0.0.1:8080 while the WebView keeps the stable
                // 47821 origin. Both listeners share the same router. On
                // desktop the extra listener lets a local cloudflared serve the
                // same catalog for `toonamora.my.id`.
                let node_listener = match tokio::net::TcpListener::bind(("127.0.0.1", 8080)).await {
                    Ok(listener) => Some(listener),
                    Err(err) => {
                        eprintln!("[TOONAMORA] Port 8080 untuk tunnel tidak tersedia: {err}");
                        None
                    }
                };

                let server = axum::serve(
                    listener,
                    toonamora::router()
                        .into_make_service_with_connect_info::<std::net::SocketAddr>(),
                )
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                });

                match node_listener {
                    Some(node_listener) => {
                        let node_server = axum::serve(
                            node_listener,
                            toonamora::router()
                                .into_make_service_with_connect_info::<std::net::SocketAddr>(),
                        );
                        tokio::select! {
                            result = server => {
                                if let Err(err) = result {
                                    eprintln!("[TOONAMORA] Server error: {err}");
                                }
                            }
                            result = node_server => {
                                if let Err(err) = result {
                                    eprintln!("[TOONAMORA] Node server error: {err}");
                                }
                            }
                        }
                    }
                    None => {
                        if let Err(err) = server.await {
                            eprintln!("[TOONAMORA] Server error: {err}");
                        }
                    }
                }
            });
        })
        .map_err(|err| format!("gagal membuat thread core: {err}"))?;

    let port = match port_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(port)) => port,
        Ok(Err(err)) => {
            let _ = shutdown_tx.send(());
            let _ = thread.join();
            return Err(err);
        }
        Err(_) => {
            let _ = shutdown_tx.send(());
            let _ = thread.join();
            return Err("core tidak siap dalam 10 detik".to_string());
        }
    };

    app.manage(ServerState {
        shutdown: Mutex::new(Some(shutdown_tx)),
        thread: Mutex::new(Some(thread)),
    });
    Ok(port)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if let Err(err) = toonamora::root_guard::relaunch_without_root() {
        eprintln!("[TOONAMORA] {err}");
        std::process::exit(1);
    }

    // Headless hook used by CI and by users who want to pre-seed the catalog
    // before launching the GUI for the first time. The container comes from
    // TOONAMORA_CATALOG_FILE instead of being compiled into the binary.
    #[cfg(not(target_os = "android"))]
    if seed_only_requested() {
        let base = std::env::var_os("TOONAMORA_BASE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let result = std::env::var_os("TOONAMORA_CATALOG_FILE")
            .map(PathBuf::from)
            .ok_or_else(|| {
                "TOONAMORA_CATALOG_FILE wajib diisi saat TOONAMORA_SEED_ONLY aktif".to_string()
            })
            .and_then(|catalog_file| {
                toonamora::init(CoreConfig {
                    base_dir: Some(base),
                    ..Default::default()
                })?;
                toonamora::catalog::seed_from_file(&catalog_file)
            });
        if let Err(err) = result {
            eprintln!("[TOONAMORA] {err}");
            std::process::exit(1);
        }
        return;
    }

    let builder = tauri::Builder::default();

    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_notification::init())
        .manage(tunnel::TunnelState::default())
        .invoke_handler(tauri::generate_handler![
            tunnel::tunnel_status,
            tunnel::unlock_tunnel,
            tunnel::lock_tunnel,
            tunnel::set_tunnel_enabled,
        ]);

    builder
        .setup(|app| {
            let port = start_core(app).map_err(std::io::Error::other)?;
            let window = app
                .get_webview_window("main")
                .ok_or_else(|| std::io::Error::other("window utama tidak ditemukan"))?;
            // Windows and Linux draw their caption inside the app bar. macOS
            // keeps the native traffic lights, so leave its decorations alone.
            #[cfg(all(desktop, not(target_os = "macos")))]
            window.set_decorations(false)?;
            let origin = format!("http://127.0.0.1:{port}");
            let url = match toonamora::app_token() {
                Some(token) => format!("{origin}/?token={token}"),
                None => format!("{origin}/"),
            };
            window.navigate(url.parse()?)?;
            window.show()?;

            // The window config already points at the preferred loopback
            // origin, but the core can fall back to a random port. Keep
            // nudging the WebView until it is on the port the core bound.
            // Compare origins only: the bootstrap URL redirects to `/`.
            let retry_window = window.clone();
            let target = url.clone();
            let origin_check = origin;
            std::thread::spawn(move || {
                for _ in 0..6 {
                    std::thread::sleep(Duration::from_millis(400));
                    let current = retry_window
                        .url()
                        .map(|value| value.to_string())
                        .unwrap_or_default();
                    if current.starts_with(&origin_check) {
                        return;
                    }
                    let _ = retry_window.navigate(target.parse().unwrap());
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("gagal menjalankan ToonAmora")
        .run(|app, event| {
            #[cfg(target_os = "android")]
            if let RunEvent::ExitRequested { api, .. } = &event {
                // NodeService keeps the process alive after the task is swiped
                // away. Prevent the Tauri loop and the loopback core from
                // shutting down with the activity, otherwise the phone stops
                // serving the tunnel while the foreground service still runs.
                api.prevent_exit();
                return;
            }

            #[cfg(not(target_os = "android"))]
            if matches!(&event, RunEvent::ExitRequested { .. } | RunEvent::Exit) {
                if let Some(state) = app.try_state::<tunnel::TunnelState>() {
                    tunnel::shutdown(&state);
                }
            }

            if matches!(&event, RunEvent::ExitRequested { .. } | RunEvent::Exit) {
                if let Some(state) = app.try_state::<ServerState>() {
                    if let Some(tx) = state.shutdown.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if matches!(&event, RunEvent::Exit) {
                        if let Some(thread) = state.thread.lock().unwrap().take() {
                            let _ = thread.join();
                        }
                    }
                }
            }
        });
}
