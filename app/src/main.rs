//! WestPlay app: the companion window (Tauri) plus the in-cabin UI host on its own thread.

// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod customize;
mod maps;
mod setup;
mod sim;
mod update;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use setup::SetupStore;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindow};
use westplay_host::maps::SetUpGame;
use westplay_host::settings::{Settings, SettingsFile, SharedSettings};
use westplay_host::{
    AccountAction, AccountRequests, BrowserGone, Config, Content, OpenRequest, SCREEN_HEIGHT, SCREEN_WIDTH, Status,
};

struct Host {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// The frame scale the host runs at (`Config.scale`; 1 = the real cab's 1280×720).
    scale: f32,
}

/// What the host is started with, kept so it can be started again at another frame scale (`restart_host`).
#[derive(Clone)]
struct HostArgs {
    open_request: Arc<OpenRequest>,
    accounts: Arc<AccountRequests>,
    settings: Arc<SharedSettings>,
    game: Arc<SetUpGame>,
    looks: Looks,
    shown_map: sim::ShownMap,
}

/// Requests from the companion window to open or close WestPlay on the truck's screen (the cabin page owns
/// that state, which it also changes itself: its sidebar's truck button, its WestPlay button, the interaction
/// key and W; the host reports it back in its status).
struct WestplayOpen(Arc<OpenRequest>);

/// The companion's sign-ins and sign-outs (YouTube, Spotify, Apple Music), for the host.
struct Accounts(Arc<AccountRequests>);

/// The player's settings: kept on disk, applied live by the host thread, changed from the companion window.
struct SettingsStore {
    file: SettingsFile,
    shared: Arc<SharedSettings>,
}

/// The companion window starts hidden and shows once its page has drawn its first screen
/// (`companion_ready`), so it never shows blank while the page loads; after this long it shows anyway.
const SHOW_ANYWAY: Duration = Duration::from_secs(8);
/// How long the app waits for the WebView2 host to tear down before leaving it behind and exiting.
const HOST_STOP_GRACE: Duration = Duration::from_secs(5);
/// Set once the app is closing (its host stops for good): nothing starts a host again after that.
pub(crate) static STOPPING: AtomicBool = AtomicBool::new(false);

/// The companion's page has drawn its first screen: the window shows.
#[tauri::command]
fn companion_ready(window: WebviewWindow) {
    if !window.is_visible().unwrap_or(false) {
        westplay_host::startup::mark("app: window shown");
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Whether the companion's window is the one in front. Windows' word: the page's own `document.hasFocus()` says
/// yes while the window comes up behind another.
#[tauri::command]
fn window_in_front(window: WebviewWindow) -> bool {
    window.hwnd().is_ok_and(|window| westplay_host::in_front(window.0 as isize))
}

/// The companion's page held its room still, or set it going again: for a log to tell what the room cost.
#[tauri::command]
fn room_held(held: bool) {
    westplay_host::log!("companion: {}", if held { "behind, its room held still" } else { "in front, its room going" });
}

#[tauri::command]
fn set_westplay_open(open: bool, request: State<WestplayOpen>) {
    request.0.request(open);
}

/// Opens Google's sign-in for YouTube in a window on the desktop (the status then says when it's done).
#[tauri::command]
fn youtube_sign_in(accounts: State<Accounts>) {
    accounts.0.youtube.request(AccountAction::SignIn);
}

/// Signs YouTube out.
#[tauri::command]
fn youtube_sign_out(accounts: State<Accounts>) {
    accounts.0.youtube.request(AccountAction::SignOut);
}

/// Runs YouTube (hidden), so the status says whether it's signed in.
#[tauri::command]
fn youtube_check(accounts: State<Accounts>) {
    accounts.0.youtube.request(AccountAction::Check);
}

/// Opens Spotify's sign-in in a window on the desktop (the status then says when it's done).
#[tauri::command]
fn spotify_sign_in(accounts: State<Accounts>) {
    accounts.0.spotify.request(AccountAction::SignIn);
}

/// Signs Spotify out.
#[tauri::command]
fn spotify_sign_out(accounts: State<Accounts>) {
    accounts.0.spotify.request(AccountAction::SignOut);
}

/// Runs Spotify's web player (hidden), so the status says whether it's signed in.
#[tauri::command]
fn spotify_check(accounts: State<Accounts>) {
    accounts.0.spotify.request(AccountAction::Check);
}

/// Opens Apple's sign-in for Apple Music in a window on the desktop (the status then says when it's done).
#[tauri::command]
fn apple_music_sign_in(accounts: State<Accounts>) {
    accounts.0.apple_music.request(AccountAction::SignIn);
}

/// Signs Apple Music out.
#[tauri::command]
fn apple_music_sign_out(accounts: State<Accounts>) {
    accounts.0.apple_music.request(AccountAction::SignOut);
}

/// Runs Apple Music's web player (hidden), so the status says whether it's signed in.
#[tauri::command]
fn apple_music_check(accounts: State<Accounts>) {
    accounts.0.apple_music.request(AccountAction::Check);
}

/// Opens QQ Music's sign-in dialog in a window on the desktop (the status then says when it's done).
#[tauri::command]
fn qq_music_sign_in(accounts: State<Accounts>) {
    accounts.0.qq_music.request(AccountAction::SignIn);
}

/// Signs QQ Music out.
#[tauri::command]
fn qq_music_sign_out(accounts: State<Accounts>) {
    accounts.0.qq_music.request(AccountAction::SignOut);
}

/// Runs QQ Music's web pages (hidden), so the status says whether it's signed in.
#[tauri::command]
fn qq_music_check(accounts: State<Accounts>) {
    accounts.0.qq_music.request(AccountAction::Check);
}

/// Opens NetEase Cloud Music's sign-in page in a window on the desktop (the status then says when it's done).
#[tauri::command]
fn netease_music_sign_in(accounts: State<Accounts>) {
    accounts.0.netease_music.request(AccountAction::SignIn);
}

/// Signs NetEase Cloud Music out.
#[tauri::command]
fn netease_music_sign_out(accounts: State<Accounts>) {
    accounts.0.netease_music.request(AccountAction::SignOut);
}

/// Runs NetEase Cloud Music's page (hidden), so the status says whether it's signed in.
#[tauri::command]
fn netease_music_check(accounts: State<Accounts>) {
    accounts.0.netease_music.request(AccountAction::Check);
}

/// The maker's Kreosus page, where players support WestPlay's development.
const SUPPORT_PAGE: &str = "https://kreosus.com/enes-less";

/// Opens the support page (Support me) in the player's browser. The address is fixed here, so the companion
/// can't open any other.
#[tauri::command]
fn open_support_page() {
    westplay_host::browser::open(SUPPORT_PAGE);
}

/// WestPlay's pages elsewhere, at the foot of the companion's list.
#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Social {
    YouTube,
    Discord,
    Patreon,
}

/// Opens one of WestPlay's pages elsewhere (its YouTube channel, its Discord, its Patreon) in the player's browser.
/// The addresses are fixed here, as the support page's.
#[tauri::command]
fn open_social(site: Social) {
    westplay_host::browser::open(match site {
        Social::YouTube => "https://www.youtube.com/@tyraness",
        Social::Discord => "https://discord.com/invite/Jt34SmwU6",
        Social::Patreon => "https://www.patreon.com/c/westmods",
    });
}

/// Where this run's `app.log` is (the About page): Documents\WestPlay\logs, or WestPlay's own data folder where
/// Documents refused it; `None` if it couldn't be made.
#[tauri::command]
fn app_log_place() -> Option<String> {
    westplay_host::log::place().map(|path| path.display().to_string())
}

/// A keyboard key's name for the player's keyboard, by its virtual-key code (the keybinds' labels); `None`
/// for a mouse button or a key without one.
#[tauri::command]
fn key_name(key: u32) -> Option<String> {
    westplay_host::settings::KeyCode::name(key)
}

#[tauri::command]
fn get_settings(store: State<SettingsStore>) -> Settings {
    store.shared.get()
}

/// Saves new settings and applies them. Values are corrected on the way in (see `westplay_host::settings`);
/// the settings as saved are returned and announced to every window (`settings-changed`).
#[tauri::command]
fn update_settings(settings: Settings, store: State<SettingsStore>, app: AppHandle) -> Result<Settings, String> {
    store.file.save(&settings).map_err(|e| format!("Couldn't save the settings: {e}"))?;
    store.shared.set(settings.clone());
    let _ = app.emit("settings-changed", &settings);
    Ok(settings)
}

fn main() {
    // Started as administrator only to copy the plugin into the game (setup asked for it): that, and done.
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = westplay_setup::plugin::run_as_administrator_copy(&args) {
        std::process::exit(code);
    }
    // One WestPlay at a time: a second only says so (held until the app ends). Before the log starts: a second
    // making the log anew would empty the running one's.
    let Some(_instance) = westplay_host::Instance::claim() else {
        westplay_host::tell_already_running();
        return;
    };
    westplay_host::log::init();
    westplay_host::startup::mark("app: started");
    let open_request = Arc::new(OpenRequest::default());
    let accounts = Arc::new(AccountRequests::default());
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Updates::default())
        .manage(WestplayOpen(open_request.clone()))
        .manage(Accounts(accounts.clone()))
        .register_asynchronous_uri_scheme_protocol(maps::SCHEME, maps::serve)
        .register_asynchronous_uri_scheme_protocol(maps::CUSTOMIZE_SCHEME, maps::serve_customize)
        .invoke_handler(tauri::generate_handler![
            companion_ready,
            window_in_front,
            room_held,
            set_westplay_open,
            youtube_sign_in,
            youtube_sign_out,
            youtube_check,
            spotify_sign_in,
            spotify_sign_out,
            spotify_check,
            apple_music_sign_in,
            apple_music_sign_out,
            apple_music_check,
            qq_music_sign_in,
            qq_music_sign_out,
            qq_music_check,
            netease_music_sign_in,
            netease_music_sign_out,
            netease_music_check,
            open_support_page,
            open_social,
            app_log_place,
            customize::customize_list,
            customize::add_wallpapers,
            customize::add_icon_set,
            customize::remove_wallpaper,
            customize::remove_icon_set,
            update::update_offer,
            update::look_for_update,
            update::install_update,
            get_settings,
            update_settings,
            key_name,
            setup::setup_state,
            setup::game_running,
            setup::prepare_maps_again,
            setup::choose_game_folder,
            setup::check_game,
            setup::install_into_game,
            setup::finish_setup,
            setup::uninstall_from_game,
            setup::remove_data,
            setup::leave_pc,
            sim::sim_maps,
            sim::sim_state,
            sim::sim_start,
            sim::sim_stop
        ])
        .setup(move |app| {
            westplay_host::startup::mark("app: window set up");
            // A page that never says it's ready (it failed to load) still shows, rather than nothing at all.
            if let Some(window) = app.get_webview_window("main") {
                std::thread::spawn(move || {
                    std::thread::sleep(SHOW_ANYWAY);
                    if !window.is_visible().unwrap_or(true) {
                        westplay_host::startup::mark("app: window shown without its page ready");
                        let _ = window.show();
                    }
                });
            }
            let config_dir = app.path().app_config_dir()?;
            let file = SettingsFile::in_dir(&config_dir);
            let shared = Arc::new(SharedSettings::new(file.load()));
            let setup = SetupStore::load(&config_dir, app.handle());
            setup::watch_installed_mods(&setup);
            // An update's plugin and mod go into the games set up by themselves, once they're closed (a game
            // that needs administrator rights is left for the companion's update window to ask about).
            setup::sync_after_update(&setup);
            let customize = customize::Customize {
                dir: app.path().app_local_data_dir()?.join(westplay_host::customize::FOLDER),
                changed: Arc::default(),
            };
            let shown_map = sim::ShownMap::default();
            let host_args = HostArgs {
                open_request: open_request.clone(),
                accounts: accounts.clone(),
                settings: shared.clone(),
                game: setup.game(),
                looks: Looks { config_dir: config_dir.clone(), customize_changed: customize.changed.clone() },
                shown_map: shown_map.clone(),
            };
            let host = start_host(app.handle(), &host_args, 1.0)?;
            app.manage(customize);
            app.manage(shown_map);
            app.manage(SettingsStore { file, shared });
            app.manage(setup);
            app.manage(host_args);
            app.manage(sim::SimControl::default());
            app.manage(std::sync::Mutex::new(host));
            sim::watch_game(app.handle());
            update::watch(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build the WestPlay app");

    app.run(|app, event| match event {
        RunEvent::Exit => stop_host(app),
        RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { .. }, .. } if label == "main" => {
            stop_host(app);
        }
        _ => {}
    });
}

/// Stops the host, so its WebView2 shuts down cleanly with the app (it quitting, or an update's installer
/// about to replace it). Once: a stopped host has nothing left to stop.
fn stop_host(app: &AppHandle) {
    STOPPING.store(true, Ordering::Relaxed);
    if let Some(host) = app.try_state::<std::sync::Mutex<Host>>() {
        let mut host = host.lock().unwrap_or_else(|e| e.into_inner());
        host.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = host.thread.take() {
            westplay_host::log!("app: closing, stopping the WebView2 host");
            // WebView2 teardown can occasionally wait forever while the game and a capture overlay are also
            // shutting down. The game already treats the host as gone once its heartbeat stops, so a bounded
            // wait keeps the visible app from remaining as an unclosable background instance.
            let deadline = Instant::now() + HOST_STOP_GRACE;
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if thread.is_finished() {
                let _ = thread.join();
                westplay_host::log!("app: the host stopped");
            } else {
                westplay_host::log!("[shutdown] the WebView2 host didn't stop within five seconds; exiting");
            }
        }
    }
}

/// How long a restart waits for the old host's thread to finish before giving up on it: another host can't start
/// on the same profile while the old one's browser is still there.
const HOST_RESTART_GRACE: Duration = Duration::from_secs(15);
/// How long the browsers of a stopped host are waited for before it starts again at another scale.
const BROWSERS_STOPPED: Duration = Duration::from_secs(5);

/// The simulated frame scale the host runs at now (1 = the real cab's 1280×720; 1.5 and 2 are simulation only).
pub(crate) fn host_scale(app: &AppHandle) -> f32 {
    app.try_state::<std::sync::Mutex<Host>>()
        .map(|host| host.lock().unwrap_or_else(|e| e.into_inner()).scale)
        .unwrap_or(1.0)
}

/// Whether the host's supervisor thread is still running.
pub(crate) fn host_alive(app: &AppHandle) -> bool {
    app.try_state::<std::sync::Mutex<Host>>()
        .map(|host| {
            host.lock().unwrap_or_else(|e| e.into_inner()).thread.as_ref().is_some_and(|thread| !thread.is_finished())
        })
        .unwrap_or(false)
}

/// Starts the host again at `scale` (1, 1.5 or 2): stops the one running and waits for its thread (and its
/// WebView2 browsers) to go, then starts a new supervisor at that scale. The supervisor's own restarts (browser
/// gone, GPU changed) keep the scale. The game may only run with the real cab's 1280×720 (`scale` 1): a larger
/// scale is refused while the game runs.
pub(crate) fn restart_host(app: &AppHandle, scale: f32) -> Result<(), String> {
    if STOPPING.load(Ordering::Relaxed) {
        return Err("the app is closing".into());
    }
    if !matches!(scale, 1.0 | 1.5 | 2.0) {
        return Err(format!("unsupported simulation resolution scale: {scale}"));
    }
    if scale != 1.0 && westplay_setup::game::running() {
        return Err("the game is running: the simulated cab can only use 1280×720 while the game runs".into());
    }
    let args = app.state::<HostArgs>();
    let host_state = app.state::<std::sync::Mutex<Host>>();
    let mut host = host_state.lock().unwrap_or_else(|e| e.into_inner());
    if host.thread.as_ref().is_some_and(|thread| !thread.is_finished()) && host.scale == scale {
        return Ok(());
    }
    host.stop.store(true, Ordering::Relaxed);
    if let Some(thread) = host.thread.take() {
        westplay_host::log!("app: restarting the host at scale {scale}");
        let deadline = Instant::now() + HOST_RESTART_GRACE;
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if !thread.is_finished() {
            host.thread = Some(thread);
            return Err("the WestPlay host didn't stop in time to change the simulation resolution".into());
        }
        let _ = thread.join();
        westplay_host::log!("app: the host stopped; waiting for its browser");
        westplay_host::wait_for_browsers(BROWSERS_STOPPED);
    }
    args.shown_map.clear_scale();
    let next = start_host(app, &args, scale).map_err(|e| format!("couldn't start the host at scale {scale}: {e}"))?;
    *host = next;
    westplay_host::log!("app: the host started at scale {scale}");
    Ok(())
}

/// What the host needs for the screen's look: where the settings are kept (the cab changes its wallpaper
/// itself), and the count of changes to the player's wallpapers and icon sets.
#[derive(Clone)]
struct Looks {
    config_dir: PathBuf,
    customize_changed: Arc<std::sync::atomic::AtomicU64>,
}

/// How a run of the host ended.
enum Ended {
    Stopped,
    BrowserGone,
    /// To draw the cab on another GPU (westplay_host::graphics).
    GpuChanged,
    Failed(String),
}

/// The host is started again after its browser fails at most this often within the window, after a pause.
const MAX_RESTARTS: usize = 5;
const RESTART_WINDOW: Duration = Duration::from_secs(60);
const RESTART_DELAY: Duration = Duration::from_secs(1);
/// How long WebView2's browsers are waited for to go before the host starts on another GPU.
const BROWSERS_GOING: Duration = Duration::from_secs(10);

/// Starts the host (its supervisor thread, which runs the host again if its browser exits or draws on another
/// GPU) at the frame `scale` (1 = the real cab's 1280×720; 1.5 and 2 are simulation only).
fn start_host(app: &AppHandle, args: &HostArgs, scale: f32) -> Result<Host, Box<dyn std::error::Error>> {
    let content = cabin_content(app);
    let data_dir = app.path().app_local_data_dir()?;
    let map_builder = setup::map_builder_file(app);
    westplay_host::log!(
        "maps: {}",
        map_builder
            .as_ref()
            .map_or("no map builder: built in WestPlay itself".into(), |file| format!("built by {}", file.display()))
    );
    let stop = Arc::new(AtomicBool::new(false));
    let events = app.clone();
    let thread_stop = stop.clone();
    let open_request = args.open_request.clone();
    let accounts = args.accounts.clone();
    let settings = args.settings.clone();
    let game = args.game.clone();
    let looks = args.looks.clone();
    let shown_map = args.shown_map.clone();
    // The host runs on a thread of its own, started again (on a new thread) if WebView2's browser process
    // exits under it (westplay_host::BrowserGone): the cabin page comes back rather than staying blank. Not
    // endlessly: a browser failing again and again is reported instead.
    let thread = std::thread::Builder::new().name("westplay-host-supervisor".into()).spawn(move || {
        let mut restarts: Vec<Instant> = Vec::new();
        loop {
            let (content, data_dir) = (content.clone(), data_dir.clone());
            let (open_request, settings, stop) = (open_request.clone(), settings.clone(), thread_stop.clone());
            let (accounts, game, map_builder) = (accounts.clone(), game.clone(), map_builder.clone());
            let status_events = events.clone();
            let (settings_events, settings_dir) = (events.clone(), looks.config_dir.clone());
            let customize_changed = looks.customize_changed.clone();
            let shown_map = shown_map.clone();
            let run = std::thread::Builder::new().name("westplay-host".into()).spawn(move || {
                let config = Config {
                    width: SCREEN_WIDTH,
                    height: SCREEN_HEIGHT,
                    scale,
                    content,
                    data_dir,
                    open_request,
                    accounts,
                    settings,
                    game,
                    map_builder,
                    on_status: Box::new(move |status| {
                        shown_map.set(status.map_folder.clone(), status.scale);
                        let _ = status_events.emit("host-status", status);
                    }),
                    // The cab's own Settings changed one (its wallpaper): kept, and the companion told.
                    on_settings: Box::new(move |settings| {
                        if let Err(error) = SettingsFile::in_dir(&settings_dir).save(settings) {
                            westplay_host::log!("[settings] couldn't save the cab's change: {error}");
                        }
                        let _ = settings_events.emit("settings-changed", settings);
                    }),
                    customize_changed,
                };
                match westplay_host::run(config, stop) {
                    Ok(()) => Ended::Stopped,
                    Err(e) if e.is::<BrowserGone>() => Ended::BrowserGone,
                    Err(e) if e.is::<westplay_host::graphics::GpuChanged>() => Ended::GpuChanged,
                    Err(e) => Ended::Failed(e.to_string()),
                }
            });
            let ended = match run.map(|thread| thread.join()) {
                Ok(Ok(ended)) => ended,
                Ok(Err(_)) => Ended::Failed("it crashed".into()),
                Err(e) => Ended::Failed(e.to_string()),
            };
            let error = match ended {
                Ended::Stopped => return,
                Ended::BrowserGone | Ended::GpuChanged if thread_stop.load(Ordering::Relaxed) => return,
                // Started again on the other GPU once the browsers have gone (one still running would refuse
                // the new arguments). Not counted as a failure.
                Ended::GpuChanged => {
                    westplay_host::wait_for_browsers(BROWSERS_GOING);
                    continue;
                }
                Ended::BrowserGone => {
                    let now = Instant::now();
                    restarts.retain(|&at| now.duration_since(at) < RESTART_WINDOW);
                    restarts.push(now);
                    if restarts.len() <= MAX_RESTARTS {
                        std::thread::sleep(RESTART_DELAY);
                        continue;
                    }
                    BrowserGone.to_string()
                }
                Ended::Failed(error) => error,
            };
            // In the log too: shown only, a player's said nothing of it (2026-11-11).
            westplay_host::log!("WestPlay engine stopped: {error}");
            let status = Status { error: Some(format!("WestPlay engine stopped: {error}")), ..Default::default() };
            let _ = events.emit("host-status", &status);
            return;
        }
    })?;
    Ok(Host { stop, thread: Some(thread), scale })
}

/// The cabin page: from the Vite dev server while developing, from the bundled UI otherwise.
fn cabin_content(app: &AppHandle) -> Content {
    if cfg!(debug_assertions)
        && let Some(dev_url) = &app.config().build.dev_url
    {
        return Content::Url(format!("{}cabin.html", dev_url.as_str()));
    }
    let bundled =
        app.path().resource_dir().map(|dir| dir.join("ui")).ok().filter(|dir| dir.join("cabin.html").exists());
    // Unbundled release builds (`cargo build --release`) use the UI build next to the sources.
    let root = bundled.unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ui/dist"));
    Content::Folder { root, page: "cabin.html".into() }
}
