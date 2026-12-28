//! The Android application: joins the screens, the field core and the phone.

mod phone;

use std::{
    sync::{Arc, OnceLock},
    thread,
    time::Duration,
};

use aedes_domain::field::Location;
use aedes_field::{Field, Http};
use tauri::{AppHandle, Manager, State, async_runtime::spawn_blocking, ipc::Response};
use time::OffsetDateTime;

use phone::Phone;

/// Between two sendings when nothing new happens.
const REST: Duration = Duration::from_secs(60);

/// Empty while the storage opens, and without a field when it could not be opened.
#[derive(Clone, Default)]
struct Core(Arc<OnceLock<Option<Field<Http>>>>);

impl Core {
    fn field(&self) -> Result<&Field<Http>, String> {
        self.0.wait().as_ref().ok_or_else(|| "storage".to_owned())
    }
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

fn open(app: &AppHandle) -> Option<Field<Http>> {
    let key = app.state::<Phone>().secret()?;
    let folder = app.path().app_data_dir().ok()?;
    std::fs::create_dir_all(&folder).ok()?;
    Field::open(&folder.join("field.db"), &key, Http::default()).ok()
}

/// Sends in the background for as long as Android keeps the process.
fn work(app: AppHandle) {
    let core = app.state::<Core>().inner().clone();
    let _ = core.0.set(open(&app));
    let Ok(field) = core.field() else { return };
    loop {
        // Without signal it tries again later; the screens show what is waiting.
        let _ = field.sync();
        follow_route(&app, Start::No);
        field.wait(REST);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(phone::plugin())
        .manage(Core::default())
        .setup(|app| {
            let app = app.handle().clone();
            thread::spawn(move || work(app));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![call, locate, directions, map_bytes])
        .run(tauri::generate_context!());
    if let Err(error) = result {
        eprintln!("the application stopped: {error}");
    }
}
