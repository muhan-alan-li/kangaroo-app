//! The job-hunt server: a menu-bar agent that owns the engine, the SQLite
//! database and the Unix socket the desktop app talks to.
//!
//! Run with no arguments for the normal menu-bar process. `--headless` keeps
//! the same engine and socket without AppKit, which is what tests and a remote
//! shell use.

mod ipc;
#[cfg(target_os = "macos")]
mod status_item;

use anyhow::Result;
use clap::Parser;
use kangaroo_engine::{Command, Engine, EngineHandle, ScanMode};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Parser)]
#[command(name = "kangaroo-server", about = "Kangaroo menu-bar server")]
struct Args {
    /// Database file. Defaults to data/state/kangaroo.db under the workspace root.
    #[arg(long)]
    db: Option<PathBuf>,
    /// Unix socket path. Defaults to data/state/kangaroo.sock under the workspace root.
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Do not install the menu-bar status item; run until killed.
    #[arg(long)]
    headless: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let workspace_root = kangaroo_core::paths::root();
    let db_path = args
        .db
        .unwrap_or_else(|| kangaroo_core::paths::state_dir(&workspace_root).join("kangaroo.db"));
    let socket_path = args
        .socket
        .unwrap_or_else(kangaroo_protocol::default_socket_path);

    // A second copy must not steal the socket from a running server.
    if ipc::socket_is_live(&socket_path) {
        eprintln!(
            "[server] another instance already answers {}",
            socket_path.display()
        );
        return Ok(());
    }

    let engine = Engine::spawn(db_path)?;
    let commands = engine.commands.clone();
    let events = engine.events.clone();
    let handle = Arc::new(Mutex::new(Some(engine)));

    ipc::serve(socket_path.clone(), commands.clone(), events)?;

    if args.headless {
        eprintln!("[server] headless; socket at {}", socket_path.display());
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }

    #[cfg(target_os = "macos")]
    {
        run_menu_bar(commands, handle, socket_path)?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        eprintln!("[server] the menu bar needs macOS; use --headless");
        let _ = handle;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_menu_bar(
    commands: flume::Sender<Command>,
    engine: Arc<Mutex<Option<EngineHandle>>>,
    socket_path: PathBuf,
) -> Result<()> {
    use status_item::{MenuAction, install};

    let (menu_tx, menu_rx) = flume::unbounded();
    install(menu_tx);

    std::thread::Builder::new()
        .name("kangaroo-menu".into())
        .spawn(move || {
            while let Ok(action) = menu_rx.recv() {
                match action {
                    MenuAction::Open => launch_app("dashboard", &socket_path),
                    MenuAction::Settings => launch_app("settings", &socket_path),
                    MenuAction::ScanNow => {
                        let _ = commands.send(Command::Scan {
                            mode: ScanMode::Quick,
                        });
                    }
                    MenuAction::Quit => {
                        if let Some(engine) = engine.lock().ok().and_then(|mut e| e.take()) {
                            let _ = engine.shutdown();
                        }
                        let _ = std::fs::remove_file(&socket_path);
                        std::process::exit(0);
                    }
                }
            }
        })?;

    status_item::run_app()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn launch_app(destination: &str, socket_path: &std::path::Path) {
    let root = kangaroo_core::paths::root();
    let executable = std::env::current_exe().ok();
    let bundled = executable.as_ref().and_then(|path| {
        let app = path.ancestors().nth(3)?;
        if app.file_name().and_then(|name| name.to_str()) == Some("KangarooHelper.app") {
            path.ancestors().nth(6)
        } else {
            Some(app)
        }
    });
    let development = root.join("target/debug/Kangaroo.app");
    let app = bundled
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .or_else(|| development.is_dir().then_some(development.as_path()));

    let socket_path = if socket_path.is_absolute() {
        socket_path.to_path_buf()
    } else {
        root.join(socket_path)
    };
    let _ = std::process::Command::new("open")
        .arg("-a")
        .arg(app.unwrap_or_else(|| std::path::Path::new("Kangaroo")))
        .arg("--env")
        .arg(format!(
            "{}={}",
            kangaroo_core::paths::ENV_ROOT,
            root.display()
        ))
        .arg("--env")
        .arg(format!(
            "{}={}",
            kangaroo_core::paths::ENV_SOCKET_PATH,
            socket_path.display()
        ))
        .arg("-u")
        .arg(format!("kangaroo://{destination}"))
        .spawn();
}
