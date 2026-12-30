//! The server, seen from the phone.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use aedes_domain::{
    access::ErrorBody,
    app::{AppReport, AppUpdate},
    field::{Batch, BatchReport, Connect, Connected},
    push::{PushApp, PushId},
};
use serde::{
    Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use sha2::{Digest, Sha256};

use crate::store::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    Offline,
    Code(String),
}

pub trait Remote: Send + Sync {
    fn connect(&self, server: &str, code: &str) -> Result<Connected, RemoteError>;
    /// The plan as the server wrote it, or nothing when it is still the one with this hash.
    fn snapshot(&self, session: &Session, known: Option<&str>) -> Result<Option<String>, RemoteError>;
    fn sync(&self, session: &Session, batch: &Batch) -> Result<BatchReport, RemoteError>;
    /// Downloads the street map, continuing where the last attempt stopped.
    fn map(&self, session: &Session, to: &Path) -> Result<(), RemoteError>;
    /// Says which version this phone has, and hears which one comes next.
    fn next_app(&self, session: &Session, has: &AppReport) -> Result<Option<AppUpdate>, RemoteError>;
    /// Downloads it, continuing like the map. Only a file identical to the one announced is kept.
    fn app(&self, session: &Session, next: &AppUpdate, to: &Path) -> Result<(), RemoteError>;
    /// Says where Firebase finds this phone, and hears its project if the server has one.
    fn push(&self, session: &Session, id: &PushId) -> Result<Option<PushApp>, RemoteError>;
}

/// Over a slow network. What was received stays for the next attempt.
const LONGEST_DOWNLOAD: Duration = Duration::from_secs(30 * 60);

fn storage() -> RemoteError {
    RemoteError::Code("storage".to_owned())
}

pub struct Http(ureq::Agent);

impl Default for Http {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            // Following one could hand the token to someone else.
            .max_redirects(0)
            .build();
        Self(config.into())
    }
}

impl Http {
    fn post<T: DeserializeOwned>(
        &self,
        url: &str,
        token: Option<&str>,
        body: &impl Serialize,
    ) -> Result<T, RemoteError> {
        let mut request = self.0.post(url).header("x-aedes", "1");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        read(request.send_json(body))
    }
}

fn read<T: DeserializeOwned>(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, RemoteError> {
    let mut response = response.map_err(|_| RemoteError::Offline)?;
    if response.status().is_success() {
        return response.body_mut().read_json().map_err(|_| RemoteError::Offline);
    }
    // Public networks answer with their own pages. Only our codes count.
    match response.body_mut().read_json::<ErrorBody>() {
        Ok(body) => Err(RemoteError::Code(body.code)),
        Err(_) => Err(RemoteError::Offline),
    }
}

impl Remote for Http {
    fn connect(&self, server: &str, code: &str) -> Result<Connected, RemoteError> {
        self.post(&format!("{server}/api/devices/connect"), None, &Connect { code: code.to_owned() })
    }

    fn snapshot(&self, session: &Session, known: Option<&str>) -> Result<Option<String>, RemoteError> {
        let url = format!("{}/api/field/snapshot", session.server);
        let mut request = self.0.get(url).header("authorization", format!("Bearer {}", session.token));
        if let Some(known) = known {
            request = request.header("if-none-match", format!("\"{known}\""));
        }
        let mut response = request.call().map_err(|_| RemoteError::Offline)?;
        match response.status().as_u16() {
            304 => Ok(None),
            200 => {
                let text = response.body_mut().read_to_string().map_err(|_| RemoteError::Offline)?;
                // Public networks answer with their own pages.
                serde_json::from_str::<IgnoredAny>(&text).map_err(|_| RemoteError::Offline)?;
                Ok(Some(text))
            }
            _ => read::<IgnoredAny>(Ok(response)).map(|_| None),
        }
    }

    fn sync(&self, session: &Session, batch: &Batch) -> Result<BatchReport, RemoteError> {
        self.post(&format!("{}/api/field/sync", session.server), Some(&session.token), batch)
    }

    fn map(&self, session: &Session, to: &Path) -> Result<(), RemoteError> {
        let part = self.download(&format!("{}/files/map.pmtiles", session.server), None, to)?;
        // Public networks answer with their own pages.
        let mut start = [0; 7];
        let read = File::open(&part).and_then(|mut file| file.read_exact(&mut start));
        keep(&part, to, read.is_ok() && start == *b"PMTiles")
    }

    fn next_app(&self, session: &Session, has: &AppReport) -> Result<Option<AppUpdate>, RemoteError> {
        self.post(&format!("{}/api/field/app", session.server), Some(&session.token), has)
    }

    fn app(&self, session: &Session, next: &AppUpdate, to: &Path) -> Result<(), RemoteError> {
        let url = format!("{}/api/field/app/{}", session.server, next.id);
        let part = self.download(&url, Some(&session.token), to)?;
        let mut hash = Sha256::new();
        let mut file = File::open(&part).map_err(|_| storage())?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match file.read(&mut buffer).map_err(|_| storage())? {
                0 => break,
                size => hash.update(&buffer[..size]),
            }
        }
        keep(&part, to, hex(&hash.finalize()) == next.sha256)
    }

    fn push(&self, session: &Session, id: &PushId) -> Result<Option<PushApp>, RemoteError> {
        self.post(&format!("{}/api/field/push", session.server), Some(&session.token), id)
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Gives the file its name once it is known to be the right one.
fn keep(part: &Path, to: &Path, is_right: bool) -> Result<(), RemoteError> {
    if !is_right {
        let _ = fs::remove_file(part);
        return Err(RemoteError::Offline);
    }
    fs::rename(part, to).map_err(|_| storage())
}

impl Http {
    /// The file, complete and still with another name.
    fn download(&self, url: &str, token: Option<&str>, to: &Path) -> Result<PathBuf, RemoteError> {
        let (part, version) = (to.with_extension("part"), to.with_extension("version"));
        let mut request = self.0.get(url).config().timeout_global(Some(LONGEST_DOWNLOAD)).build();
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        if let (Ok(have), Ok(version)) = (fs::metadata(&part), fs::read_to_string(&version)) {
            request = request.header("range", format!("bytes={}-", have.len())).header("if-unmodified-since", version);
        }
        let mut response = request.call().map_err(|_| RemoteError::Offline)?;
        let mut file = match response.status().as_u16() {
            206 => File::options().append(true).open(&part),
            200 => {
                let changed = response.headers().get("last-modified").and_then(|v| v.to_str().ok()).unwrap_or_default();
                fs::write(&version, changed).and_then(|()| File::create(&part))
            }
            204 => return Err(RemoteError::Code("no_map".to_owned())),
            // The file on the server is another one now, so what was received is useless.
            412 | 416 if part.exists() => {
                fs::remove_file(&part).map_err(|_| storage())?;
                return self.download(url, token, to);
            }
            _ => return Err(RemoteError::Offline),
        }
        .map_err(|_| storage())?;
        let missing = response.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let mut body = response.body_mut().as_reader();
        let mut buffer = vec![0; 64 * 1024];
        let mut received = 0;
        loop {
            let size = match body.read(&mut buffer) {
                Ok(0) => break,
                Ok(size) => size,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(RemoteError::Offline),
            };
            if file.write_all(&buffer[..size]).is_err() {
                // Without space, what was received would only leave less for the records.
                let _ = fs::remove_file(&part);
                return Err(storage());
            }
            received += size as u64;
        }
        if missing.is_some_and(|missing| missing != received) {
            return Err(RemoteError::Offline);
        }
        file.sync_all().map_err(|_| storage())?;
        Ok(part)
    }
}
