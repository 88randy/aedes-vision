//! What only Android can do. The other side is `PhonePlugin.kt`.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use aedes_domain::field::Location;
use base64::{Engine, prelude::BASE64_STANDARD};
use serde::{Deserialize, Serialize};
use tauri::{
    Manager, Wry,
    ipc::{Channel, InvokeResponseBody},
    plugin::{Builder, PluginHandle, TauriPlugin},
};
use time::OffsetDateTime;

pub struct Phone {
    android: PluginHandle<Wry>,
    recording: Arc<AtomicBool>,
}

#[derive(Deserialize)]
struct Secret {
    key: String,
}

#[derive(Deserialize)]
struct Found {
    location: Option<Location>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Update {
    Position {
        #[serde(flatten)]
        location: Location,
        /// Milliseconds since 1970, in the clock of the phone.
        at: i64,
    },
    Stopped {},
}

#[derive(Serialize)]
struct Route {
    ask: bool,
    positions: Channel,
}

#[derive(Deserialize)]
pub struct Status {
    pub name: String,
    pub code: i64,
    /// Downloading may cost money.
    pub metered: bool,
}

#[derive(Serialize)]
struct Install<'a> {
    path: &'a Path,
    ask: bool,
}

#[derive(Deserialize)]
struct Installed {
    problem: Option<String>,
}

#[derive(Serialize)]
struct Place {
    latitude: f64,
    longitude: f64,
}

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("phone")
        .setup(|app, api| {
            let android = api.register_android_plugin("mx.aedesvision.field", "PhonePlugin")?;
            app.manage(Phone { android, recording: Arc::default() });
            Ok(())
        })
        .build()
}

impl Phone {
    /// The key of the database, protected by the Android Keystore.
    pub fn secret(&self) -> Option<[u8; 32]> {
        let secret: Secret = self.android.run_mobile_plugin("secret", ()).ok()?;
        BASE64_STANDARD.decode(secret.key).ok()?.try_into().ok()
    }

    pub fn locate(&self) -> Option<Location> {
        self.android.run_mobile_plugin::<Found>("locate", ()).ok()?.location
    }

    pub fn directions(&self, latitude: f64, longitude: f64) {
        let _ = self.android.run_mobile_plugin::<()>("directions", Place { latitude, longitude });
    }

    pub fn status(&self) -> Option<Status> {
        self.android.run_mobile_plugin("status", ()).ok()
    }

    /// Waits until the person leaves the app.
    pub fn wait_until_left(&self) -> bool {
        self.android.run_mobile_plugin::<()>("left", ()).is_ok()
    }

    /// Returns only when it did not work, with the problem if there was one.
    pub fn install(&self, path: &Path, ask: bool) -> Option<String> {
        match self.android.run_mobile_plugin::<Installed>("install", Install { path, ask }) {
            Ok(answer) => answer.problem,
            Err(_) => Some("failed".to_owned()),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.load(Ordering::SeqCst)
    }

    pub fn start_route(&self, ask: bool, save: impl Fn(Location, OffsetDateTime) + Send + Sync + 'static) {
        if self.recording.swap(true, Ordering::SeqCst) {
            return;
        }
        let recording = self.recording.clone();
        let positions = Channel::new(move |body| {
            let InvokeResponseBody::Json(text) = body else { return Ok(()) };
            match serde_json::from_str(&text) {
                Ok(Update::Position { location, at }) => {
                    if let Ok(at) = OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000_000) {
                        save(location, at);
                    }
                }
                Ok(Update::Stopped {}) => recording.store(false, Ordering::SeqCst),
                Err(_) => {}
            }
            Ok(())
        });
        if self.android.run_mobile_plugin::<()>("startRoute", Route { ask, positions }).is_err() {
            self.recording.store(false, Ordering::SeqCst);
        }
    }

    pub fn stop_route(&self) {
        if self.recording.swap(false, Ordering::SeqCst) {
            let _ = self.android.run_mobile_plugin::<()>("stopRoute", ());
        }
    }
}
