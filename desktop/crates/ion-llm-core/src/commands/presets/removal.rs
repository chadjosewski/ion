//! Deleting presets without leaving auto-start bound to one that is gone.
//!
//! An installed auto-start that starts a preset being deleted is asked about
//! first, then changed, and only then is the preset deleted. The scheduler is
//! reached only through the closures `remove` passes in, so the tests use none.
use std::future::Future;

use serde::{Deserialize, Serialize};

use super::{Preset, PresetStore};
use crate::commands::server::ServerConfig;
use crate::commands::settings::{self, AutostartStatus};
use crate::error::ErrorCode;
use crate::launch_policy::Decision;
use crate::paths::DataRoot;
use crate::state::AppState;
use crate::{IonError, IonResult};

/// Held by everything that binds auto-start or deletes a preset, so neither
/// happens between the other's check and its change. Taken before the
/// platform's own lock, never inside it.
pub(crate) static AUTOSTART_PRESET: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a delete removes: one preset, or "Clear all presets".
#[derive(Debug, Clone, Copy)]
pub(crate) enum Target<'a> {
    One(&'a str),
    All,
}

/// The user's answer to the question `review` names.
#[derive(Debug, Clone, Deserialize)]
pub struct AutostartAnswer {
    pub review: String,
    #[serde(flatten)]
    pub choice: AutostartChoice,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum AutostartChoice {
    /// Bind auto-start to another preset.
    Rebind { preset_id: String },
    /// Remove auto-start, which also stops its server.
    Remove,
    /// Leave auto-start as it is: nothing is known to start the preset.
    Leave,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PresetRemoval {
    Deleted,
    /// Nothing changed: the user decides about auto-start first.
    ConfirmAutostart(AutostartQuestion),
}

/// What auto-start has to do with the presets being deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutostartUse {
    /// The installed auto-start starts one of them.
    Bound,
    /// ion cannot find out what it starts; `reason` says why.
    Unknown,
    /// It starts none of them: only asked when that changed after an answer.
    Unbound,
}

#[derive(Debug, Serialize)]
pub struct AutostartQuestion {
    /// Names the facts below; an answer to other facts asks again.
    pub review: String,
    pub autostart: AutostartUse,
    /// The bound preset's name.
    pub preset_name: Option<String>,
    /// Whether its server runs now; a re-bind is refused while it does.
    pub running: Option<bool>,
    pub reason: Option<String>,
    /// The presets a re-bind can choose; empty when all are deleted.
    pub presets: Vec<PresetName>,
    /// The default among `presets`.
    pub default_id: Option<String>,
    /// The deleted preset is the default, so a re-bind's choice becomes it.
    pub becomes_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PresetName {
    pub id: String,
    pub name: String,
}

/// What is known of the installed auto-start and the presets being deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Bound {
    No,
    Yes { id: String, running: Option<bool> },
    Unknown(String),
}

fn deletes(target: Target<'_>, store: &PresetStore, id: &str) -> bool {
    store.presets.iter().any(|preset| preset.id == id)
        && match target {
            Target::One(one) => one == id,
            Target::All => true,
        }
}

/// What is known of auto-start, from the binding ion recorded and, only when
/// that names a preset being deleted, the scheduler's `status`.
async fn bound_to(
    store: &PresetStore,
    target: Target<'_>,
    recorded: IonResult<Option<String>>,
    status: impl Future<Output = IonResult<AutostartStatus>>,
) -> Bound {
    match recorded {
        Err(error) => return Bound::Unknown(error.detail()),
        Ok(Some(id)) if deletes(target, store, &id) => {}
        Ok(_) => return Bound::No,
    }
    match status.await {
        Ok(status) if !status.installed => Bound::No,
        Ok(status) => match status.bound_preset_id {
            Some(id) if deletes(target, store, &id) => Bound::Yes {
                id,
                running: status.task_running,
            },
            Some(_) => Bound::No,
            None => Bound::Unknown("The installed auto-start names no preset.".into()),
        },
        // Linux and macOS: the binding outlived its definition and its job.
        Err(IonError::Failure(failure)) if failure.code == ErrorCode::NotFound => Bound::No,
        Err(error) => Bound::Unknown(error.detail()),
    }
}

fn question(store: &PresetStore, target: Target<'_>, bound: &Bound) -> AutostartQuestion {
    let named = |id: &str| store.presets.iter().find(|preset| preset.id == id);
    let deleted_default =
        matches!(target, Target::One(id) if store.default_id.as_deref() == Some(id));
    let (autostart, id, running, reason) = match bound {
        Bound::Yes { id, running } => (AutostartUse::Bound, Some(id), *running, None),
        Bound::Unknown(reason) => (AutostartUse::Unknown, None, None, Some(reason.clone())),
        Bound::No => (AutostartUse::Unbound, None, None, None),
    };
    let presets: Vec<PresetName> = match (target, autostart) {
        (Target::One(one), AutostartUse::Bound) => store
            .presets
            .iter()
            .filter(|preset| preset.id != one)
            .map(|preset| PresetName {
                id: preset.id.clone(),
                name: preset.name.clone(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let default_id = store
        .default_id
        .clone()
        .filter(|id| presets.iter().any(|preset| &preset.id == id));
    let one = match target {
        Target::One(one) => Some(one),
        Target::All => None,
    };
    let names: Vec<(&str, &str)> = store
        .presets
        .iter()
        .map(|preset| (preset.id.as_str(), preset.name.as_str()))
        .collect();
    AutostartQuestion {
        review: serde_json::json!([one, autostart, id, names, store.default_id]).to_string(),
        autostart,
        preset_name: id
            .and_then(|id| named(id))
            .map(|preset| preset.name.clone()),
        running,
        reason,
        becomes_default: deleted_default && !presets.is_empty(),
        presets,
        default_id,
    }
}

/// `error` with its message put in context; its code and details stay.
fn explained(mut error: IonError, message: impl FnOnce(&str) -> String) -> IonError {
    if let IonError::Failure(failure) = &mut error {
        failure.message = message(&failure.message);
    }
    error
}

/// Deletes `target`: at once when auto-start does not start it, else as
/// `answer` says, and with no answer to these facts it asks and changes
/// nothing. Auto-start changes first; when that fails, nothing is deleted.
/// `rebind` returns false when no job is registered any more, and `delete`
/// takes the preset auto-start was bound to instead.
async fn remove_presets<R, U, D>(
    store: &PresetStore,
    target: Target<'_>,
    bound: Bound,
    answer: Option<AutostartAnswer>,
    rebind: impl FnOnce(Preset) -> R,
    uninstall: impl FnOnce() -> U,
    delete: impl FnOnce(Option<String>) -> D,
) -> IonResult<PresetRemoval>
where
    R: Future<Output = IonResult<bool>>,
    U: Future<Output = IonResult<()>>,
    D: Future<Output = IonResult<()>>,
{
    let what = match target {
        Target::One(id) => match store.presets.iter().find(|preset| preset.id == id) {
            Some(preset) => format!("\"{}\"", preset.name),
            // Gone already: there is nothing to ask about.
            None => return delete(None).await.map(|()| PresetRemoval::Deleted),
        },
        Target::All => "the presets".into(),
    };
    let kept = match target {
        Target::One(_) => format!("{what} was not deleted"),
        Target::All => format!("{what} were not deleted"),
    };
    let asked = question(store, target, &bound);
    let choice = match answer {
        None if bound == Bound::No => AutostartChoice::Leave,
        Some(answer) if answer.review == asked.review => answer.choice,
        _ => return Ok(PresetRemoval::ConfirmAutostart(asked)),
    };
    // What auto-start does now, for a delete that fails after the change.
    let mut changed = None;
    let mut rebound = None;
    match (&bound, choice) {
        (Bound::Yes { .. }, AutostartChoice::Rebind { preset_id })
            if asked.presets.iter().any(|preset| preset.id == preset_id) =>
        {
            let preset = store.presets.iter().find(|preset| preset.id == preset_id);
            let preset = preset.expect("the question lists saved presets").clone();
            let name = preset.name.clone();
            let installed = rebind(preset).await.map_err(|error| {
                explained(error, |why| {
                    format!("Auto-start could not be re-bound to \"{name}\", so {kept}. {why}")
                })
            })?;
            if installed {
                changed = Some(format!("Auto-start now starts \"{name}\" at sign-in"));
            }
            rebound = Some(preset_id);
        }
        (Bound::Yes { .. }, AutostartChoice::Remove) => {
            uninstall().await.map_err(|error| {
                explained(error, |why| {
                    format!("Auto-start could not be removed, so {kept}. {why}")
                })
            })?;
            changed = Some("Auto-start was removed".into());
        }
        (Bound::Unknown(_) | Bound::No, AutostartChoice::Leave) => {}
        _ => return Ok(PresetRemoval::ConfirmAutostart(asked)),
    }
    delete(rebound).await.map_err(|error| match changed {
        Some(changed) => explained(error, |why| {
            format!("{changed}, but ion could not delete {what}. {why}")
        }),
        None => error,
    })?;
    Ok(PresetRemoval::Deleted)
}

/// The checks a re-bind passes before the scheduler is reached: the saved
/// network confirmation, then the options and launch policy (`gate`).
fn check_rebind(
    root: &DataRoot,
    preset: &Preset,
    gate: impl FnOnce(&ServerConfig) -> IonResult<Option<Decision>>,
) -> IonResult<()> {
    let config = preset.server_config();
    crate::net::validate_preset_for_autostart(root, preset, &config)?;
    match gate(&config)? {
        None => Ok(()),
        Some(decision) => Err(IonError::validation(format!(
            "A launch policy refuses it: {}",
            decision.headline
        ))),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> IonResult<T> + Send + 'static,
) -> IonResult<T> {
    tokio::task::spawn_blocking(work).await.map_err(|e| {
        IonError::internal(format!(
            "Preset deletion stopped: {e}. Restart ion and check your presets before retrying."
        ))
    })?
}

/// Deletes one preset or all of them, asking about auto-start first when the
/// installed one starts a preset that goes.
pub(crate) async fn remove(
    state: &AppState,
    target: Target<'_>,
    answer: Option<AutostartAnswer>,
) -> IonResult<PresetRemoval> {
    let _binding = AUTOSTART_PRESET.lock().await;
    let root = state.data_root.clone();
    let (store, recorded) = blocking(move || {
        Ok((
            super::list_presets_recovering_sync(&root)?,
            settings::autostart_bound_preset_id(&root),
        ))
    })
    .await?;
    let root = &state.data_root;
    let bound = bound_to(&store, target, recorded, settings::autostart_status(root)).await;
    remove_presets(
        &store,
        target,
        bound,
        answer,
        |preset| async move {
            let handle = tokio::runtime::Handle::current();
            let (ext, root) = (state.extensions.clone(), root.clone());
            let checked = preset.clone();
            blocking(move || {
                check_rebind(&root, &checked, |config| {
                    crate::commands::server::save_gate(&handle, &ext, &root, config)
                })
            })
            .await?;
            settings::rebind_autostart_impl(state, &preset).await
        },
        || async move {
            let Err(error) = settings::uninstall_autostart_impl(root).await else {
                return Ok(());
            };
            // The binding goes last: without it the removal was done, and only
            // the status read after it failed.
            let root = root.clone();
            match blocking(move || settings::autostart_bound_preset_id(&root)).await {
                Ok(None) => Ok(()),
                _ => Err(error),
            }
        },
        |rebound| {
            let root = root.clone();
            let one = match target {
                Target::One(id) => Some(id.to_owned()),
                Target::All => None,
            };
            blocking(move || match one {
                Some(id) => super::delete_preset_at(
                    &root,
                    || super::store_location(&root),
                    &id,
                    rebound.as_deref(),
                ),
                None => super::clear_store_at(&root, || super::store_location(&root)),
            })
        },
    )
    .await
}

#[cfg(test)]
mod tests;
