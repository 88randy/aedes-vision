//! The server, seen from the phone.

use std::time::Duration;

use aedes_domain::{
    access::ErrorBody,
    field::{Batch, BatchReport, Connect, Connected, Snapshot},
};
use serde::{Serialize, de::DeserializeOwned};

use crate::store::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteError {
    Offline,
    Code(String),
}

pub trait Remote: Send + Sync {
    fn connect(&self, server: &str, code: &str) -> Result<Connected, RemoteError>;
    fn snapshot(&self, session: &Session) -> Result<Snapshot, RemoteError>;
    fn sync(&self, session: &Session, batch: &Batch) -> Result<BatchReport, RemoteError>;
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

    fn snapshot(&self, session: &Session) -> Result<Snapshot, RemoteError> {
        let url = format!("{}/api/field/snapshot", session.server);
        read(self.0.get(url).header("authorization", format!("Bearer {}", session.token)).call())
    }

    fn sync(&self, session: &Session, batch: &Batch) -> Result<BatchReport, RemoteError> {
        self.post(&format!("{}/api/field/sync", session.server), Some(&session.token), batch)
    }
}
