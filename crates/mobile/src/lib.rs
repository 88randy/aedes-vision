//! The Android application: joins the screens, the field core and the phone.

mod phone;

use std::{
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use aedes_domain::field::Location;
use aedes_field::{Field, Http};
use tauri::{AppHandle, Manager, State, async_runtime::spawn_blocking, ipc::Response};
use time::OffsetDateTime;

use phone::{Heard, Phone};

/// Between two sendings when nothing new happens.
const REST: Duration = Duration::from_secs(60);

/// Between two questions about the next version and about Firebase.
const APP_REST: Duration = Duration::from_secs(15 * 60);

/// Empty while the storage opens, and without a field when it could not be opened.
#[derive(Clone, Default)]
struct Core(Arc<OnceLock<Option<Field<Http>>>>);

impl Core {
    fn field(&self) -> Result<&Field<Http>, String> {
        self.0.wait().as_ref().ok_or_else(|| "storage".to_owned())
    }
}

/// What Firebase said, which only makes everything arrive sooner.
#[derive(Default)]
struct Push {
    /// Where it finds this phone.
    id: Mutex<Option<String>>,
    /// The person already has a notice of what the next sending brings.
    has_told: AtomicBool,
}

/// Tells the server where Firebase finds this phone, as soon as both are known.
fn follow_push(app: &AppHandle) {
    let core = app.state::<Core>();
    let Ok(field) = core.field() else { return };
    let id = app.state::<Push>().id.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Ok(Some(project)) = field.register_push(id) else { return };
    let handle = app.clone();
    app.state::<Phone>().listen(&project, move |heard| {
        let push = handle.state::<Push>();
        match heard {
            Heard::Registered { id } => {
                let before = push.id.lock().unwrap_or_else(PoisonError::into_inner).replace(id.clone());
                if before.as_ref() != Some(&id) {
                    let app = handle.clone();
                    thread::spawn(move || {
                        if let Ok(field) = app.state::<Core>().field() {
                            let _ = field.register_push(Some(id));
                        }
                    });
                }
            }
            Heard::News { told } => {
                push.has_told.store(told, Ordering::SeqCst);
                if let Some(Some(field)) = handle.state::<Core>().0.get() {
                    field.wake();
                }
            }
        }
    });
}

/// When the route may start. Android only allows it while the app is on screen.
#[derive(Clone, Copy, PartialEq)]
enum Start {
    No,
    /// Only with the permission already given.
    IfAllowed,
    /// Asking for the permission, which happens once per workday.
    Asking,
}

/// Starts and stops the route with the workday.
fn follow_route(app: &AppHandle, start: Start) {
    let core = app.state::<Core>();
    let Ok(field) = core.field() else { return };
    let phone = app.state::<Phone>();
    match field.records_route(OffsetDateTime::now_utc()) {
        Ok(true) if start != Start::No => {
            let core = core.inner().clone();
            phone.start_route(start == Start::Asking, move |location, at| {
                if let Ok(field) = core.field() {
                    let _ = field.save_position(location, at);
                }
            });
        }
        Ok(false) => phone.stop_route(),
        _ => {}
    }
    field.set_recording(phone.is_recording());
}

#[tauri::command]
async fn call(app: AppHandle, name: String, args: String) -> Result<String, String> {
    let work = move || {
        let answer = app.state::<Core>().field()?.call_text(&name, &args);
        match name.as_str() {
            // It belongs to another person now.
            "connect" if answer.is_ok() => {
                let app = app.clone();
                thread::spawn(move || follow_push(&app));
            }
            // The day begins, so it is clear what the notices are for.
            "start_workday" if answer.is_ok() => app.state::<Phone>().allow_notices(),
            _ => {}
        }
        follow_route(&app, if name == "start_workday" { Start::Asking } else { Start::IfAllowed });
        answer
    };
    spawn_blocking(work).await.map_err(|_| "storage".to_owned())?
}

/// Part of the street map.
#[tauri::command]
async fn map_bytes(app: AppHandle, offset: u64, length: u64) -> Result<Response, String> {
    let read = move || app.state::<Core>().field()?.map_bytes(offset, length);
    spawn_blocking(read).await.map_err(|_| "storage".to_owned())?.map(Response::new)
}

#[tauri::command]
async fn locate(app: AppHandle) -> Option<String> {
    let find = move || app.state::<Phone>().locate();
    let location: Location = spawn_blocking(find).await.ok()??;
    serde_json::to_string(&location).ok()
}

#[tauri::command]
fn directions(phone: State<Phone>, latitude: f64, longitude: f64) {
    phone.directions(latitude, longitude);
}

/// The person asked for it, so Android may show its question.
#[tauri::command]
async fn install(app: AppHandle) -> Result<(), String> {
    let work = move || install_app(&app, true);
    spawn_blocking(work).await.map_err(|_| "storage".to_owned())?
}

fn install_app(app: &AppHandle, ask: bool) -> Result<(), String> {
    let core = app.state::<Core>();
    let field = core.field()?;
    let Some(file) = field.app_to_install(!ask, OffsetDateTime::now_utc())? else { return Ok(()) };
    let Some(problem) = app.state::<Phone>().install(&file, ask) else { return Ok(()) };
    field.app_failed(&problem)?;
    if ask { Err("app_problem".to_owned()) } else { Ok(()) }
}

/// Apart from the records, which never wait for a download.
fn follow_versions(app: &AppHandle) {
    let core = app.state::<Core>().inner().clone();
    let Ok(field) = core.field() else { return };
    loop {
        follow_push(app);
        if let Some(status) = app.state::<Phone>().status() {
            // Without signal it tries again later.
            let _ = field.check_app(&status.name, status.code).and_then(|()| field.download_app(!status.metered));
        }
        thread::sleep(APP_REST);
    }
}

/// Never in front of someone, because Android closes the app. A few times at most, because each one copies the file.
fn install_when_left(app: &AppHandle) {
    let mut attempts = 0;
    while attempts < 3 && app.state::<Phone>().wait_until_left() {
        let core = app.state::<Core>();
        let Ok(field) = core.field() else { return };
        if field.app_to_install(true, OffsetDateTime::now_utc()).is_ok_and(|file| file.is_some()) {
            attempts += 1;
            let _ = install_app(app, false);
        }
    }
}

fn open(app: &AppHandle) -> Option<Field<Http>> {
    let key = app.state::<Phone>().secret()?;
    let folder = app.path().app_data_dir().ok()?;
    std::fs::create_dir_all(&folder).ok()?;
    Field::open(&folder.join("field.db"), &key, Http::default()).ok()
}

/// The Keystore may fail for a moment after the phone starts.
fn open_patiently(app: &AppHandle) -> Option<Field<Http>> {
    (0..5).find_map(|attempt| {
        thread::sleep(Duration::from_millis(500 * attempt));
        open(app)
    })
}

/// Sends in the background for as long as Android keeps the process.
fn work(app: AppHandle) {
    let core = app.state::<Core>().inner().clone();
    let _ = core.0.set(open_patiently(&app));
    let Ok(field) = core.field() else { return };
    loop {
        // Without signal it tries again later; the screens show what is waiting.
        let is_current = field.sync().is_ok();
        follow_route(&app, Start::No);
        if is_current {
            let has_told = app.state::<Push>().has_told.swap(false, Ordering::SeqCst);
            if let Ok(Some(news)) = field.news()
                && !has_told
            {
                app.state::<Phone>().tell(news);
            }
        }
        field.wait(REST);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(phone::plugin())
        .manage(Core::default())
        .manage(Push::default())
        .setup(|app| {
            let app = app.handle().clone();
            let (versions, leaving) = (app.clone(), app.clone());
            thread::spawn(move || work(app));
            thread::spawn(move || follow_versions(&versions));
            thread::spawn(move || install_when_left(&leaving));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, locate, directions, map_bytes, install])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("the application stopped: {error}");
    }
}
