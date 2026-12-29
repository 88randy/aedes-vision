//! The next version of the app: heard of, downloaded and ready to install, without ever stopping the work.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::PoisonError,
};

use aedes_domain::{
    app::{AppReport, AppUpdate},
    phone::NextApp,
};
use time::OffsetDateTime;

use crate::{
    Field, Problem, Remote, Result, code, open_workday,
    store::{Store, Versions},
};

impl<R: Remote> Field<R> {
    fn file_of(&self, next: &AppUpdate) -> PathBuf {
        self.map.with_file_name(format!("app-{}.apk", next.code))
    }

    /// What this phone has now, and what comes next according to the server.
    pub fn check_app(&self, name: &str, version: i64) -> Result<()> {
        let (session, problem) = {
            let store = self.store();
            let Some(session) = store.session().map_err(Problem::from)? else { return Ok(()) };
            let known = store.versions().map_err(Problem::from)?.filter(|known| known.has.code == version);
            (session, known.and_then(|known| known.has.problem))
        };
        let has = AppReport { name: name.to_owned(), code: version, problem };
        let next = self.remote.next_app(&session, &has).map_err(code)?.filter(|next| next.code > version);
        // Without the turn, a download that just ended could be deleted.
        let _turn = self.downloading.lock().unwrap_or_else(PoisonError::into_inner);
        let store = self.store();
        if store.session().map_err(Problem::from)?.as_ref() != Some(&session) {
            return Ok(());
        }
        let known = store.versions().map_err(Problem::from)?;
        let is_same = known.is_some_and(|known| known.next.map(|n| n.id) == next.as_ref().map(|n| n.id));
        // The problem was with another version, so the server hears that it is over.
        let is_over = has.problem.is_some() && !is_same;
        let has = if is_over { AppReport { problem: None, ..has } } else { has };
        self.forget_files_except(next.as_ref());
        store.save_versions(&Versions { has: has.clone(), next }).map_err(Problem::from)?;
        drop(store);
        if is_over {
            self.remote.next_app(&session, &has).map_err(code)?;
        }
        Ok(())
    }

    /// Stopped or already installed versions leave no file behind.
    fn forget_files_except(&self, next: Option<&AppUpdate>) {
        let wanted = next.map(|next| self.file_of(next).with_extension(""));
        let Some(Ok(files)) = self.map.parent().map(fs::read_dir) else { return };
        for path in files.flatten().map(|file| file.path()) {
            let is_app = path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("app-"));
            if is_app && Some(path.with_extension("")) != wanted {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// With mobile data only when the person asks for it or nobody can work without it.
    pub fn download_app(&self, with_any_network: bool) -> Result<()> {
        let _turn = self.downloading.lock().unwrap_or_else(PoisonError::into_inner);
        let (session, versions) = {
            let store = self.store();
            (store.session().map_err(Problem::from)?, store.versions().map_err(Problem::from)?)
        };
        let (Some(session), Some(next)) = (session, versions.and_then(|v| v.next)) else { return Ok(()) };
        let to = self.file_of(&next);
        if to.is_file() || !(with_any_network || next.is_required) {
            return Ok(());
        }
        self.remote.app(&session, &next, &to).map_err(code)
    }

    /// The file to install. Never during a workday, and by itself only when everything was sent.
    pub fn app_to_install(&self, by_itself: bool, now: OffsetDateTime) -> Result<Option<PathBuf>> {
        let store = self.store();
        let Some(session) = store.session().map_err(Problem::from)? else { return Ok(None) };
        let Some(versions) = store.versions().map_err(Problem::from)? else { return Ok(None) };
        let is_waiting = store.count(session.owner, "waiting").map_err(Problem::from)? > 0;
        if open_workday(&store, session.owner, now)?.is_some()
            || (by_itself && (is_waiting || versions.has.problem.is_some()))
        {
            return Ok(None);
        }
        Ok(versions.next.map(|next| self.file_of(&next)).filter(|file| Path::is_file(file)))
    }

    /// The server hears of it with the next check.
    pub fn app_failed(&self, problem: &str) -> Result<()> {
        let store = self.store();
        if let Some(mut versions) = store.versions().map_err(Problem::from)? {
            versions.has.problem = Some(problem.to_owned());
            store.save_versions(&versions).map_err(Problem::from)?;
        }
        Ok(())
    }

    pub(crate) fn next_app(&self, store: &Store) -> Result<Option<NextApp>> {
        let Some(Versions { has, next: Some(next) }) = store.versions().map_err(Problem::from)? else {
            return Ok(None);
        };
        Ok(Some(NextApp {
            is_ready: self.file_of(&next).is_file(),
            name: next.name,
            notes: next.notes,
            size: next.size,
            is_required: next.is_required,
            has_problem: has.problem.is_some(),
        }))
    }
}
