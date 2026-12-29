//! Serves the compiled interface.

use std::{io, path::Path};

use axum::{
    Router,
    http::{HeaderValue, StatusCode, Uri, header},
    response::{Html, IntoResponse},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use tower_http::{services::ServeDir, set_header::SetResponseHeaderLayer};

pub struct Web {
    pub router: Router,
    /// Inline scripts the page is allowed to run, for the content security policy.
    pub script_hashes: String,
}

pub fn load(directory: &Path) -> io::Result<Web> {
    let index = std::fs::read_to_string(directory.join("index.html"))?;
    let script_hashes = script_hashes(&index);
    let page = move |uri: Uri| async move {
        // A missing file is an error; any other path is a screen of the interface.
        if uri.path().rsplit('/').next().is_some_and(|name| name.contains('.')) {
            return StatusCode::NOT_FOUND.into_response();
        }
        Html(index).into_response()
    };
    let files = ServeDir::new(directory)
        .append_index_html_on_directories(false)
        .fallback(axum::handler::HandlerWithoutStateExt::into_service(page));
    // Always asked for, and answered in a moment when it is the same. The names of some files do not
    // change with a new version, and an old one next to the new ones breaks the page.
    let router = Router::new()
        .fallback_service(files)
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")));
    Ok(Web { router, script_hashes })
}

/// The street map, for everyone. It is optional, so a missing file is an answer and not an error.
/// The rest of the directory is how the server makes it.
pub fn files(directory: &Path) -> Router {
    let missing = || async { StatusCode::NO_CONTENT };
    let files = ServeDir::new(directory)
        .append_index_html_on_directories(false)
        .fallback(axum::handler::HandlerWithoutStateExt::into_service(missing));
    Router::new()
        .route_service("/map.pmtiles", files)
        .layer(SetResponseHeaderLayer::overriding(header::CACHE_CONTROL, HeaderValue::from_static("no-cache")))
}

fn script_hashes(page: &str) -> String {
    page.split("<script")
        .skip(1)
        .filter_map(|rest| rest.split_once('>')?.1.split_once("</script>"))
        .filter(|(script, _)| !script.is_empty())
        .map(|(script, _)| format!(" 'sha256-{}'", STANDARD.encode(Sha256::digest(script))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::script_hashes;

    #[test]
    fn only_inline_scripts_are_hashed() {
        assert_eq!(script_hashes("<script src=\"/a.js\"></script>"), "");
        // Known value: printf 'alert(1)' | openssl dgst -sha256 -binary | base64
        assert_eq!(
            script_hashes("<script type=\"module\">alert(1)</script>"),
            " 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='"
        );
    }
}
