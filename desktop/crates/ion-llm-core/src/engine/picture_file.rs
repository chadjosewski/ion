//! The picture file of a model: the multimodal projector llama-server loads
//! with `--mmproj`. The engine reads it only after it has loaded the whole
//! model, and stops when it cannot use it, so ion looks at the file's header
//! before the start. An address beside the file (`--mmproj-url`) makes the
//! engine download into that very file, so such a launch keeps none.
use super::launch::{EnvChange, PreparedLaunch, Resolved};
use crate::commands::server::ServerConfig;
use crate::launch_policy::{Decision, Finding};
use crate::model_context::picture::{self, Gguf};
use std::borrow::Cow;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The field as `RecordedPreset` and the desktop name it.
const FIELD: &str = "advanced/mmproj";
/// The variable and the `config.ini` keys that name an address, the key that
/// counts first.
const ADDRESS_VARIABLE: &str = "LLAMA_ARG_MMPROJ_URL";
const ADDRESS_KEYS: [&str; 3] = ["mmu", "mmproj-url", ADDRESS_VARIABLE];

/// The options besides `--mmproj` itself that say where the picture file
/// comes from, or that there is none.
pub(super) fn source_option(flag: &str) -> bool {
    matches!(
        flag,
        "--mmproj"
            | "-mm"
            | "--mmproj-url"
            | "-mmu"
            | "--mmproj-auto"
            | "--no-mmproj"
            | "--no-mmproj-auto"
    )
}

/// Why `file` cannot name the picture file, phrased to follow the option's
/// name. The app and the sign-in launcher run in different folders, so a
/// relative path would name two files.
pub(super) fn check(file: &str) -> Result<(), &'static str> {
    if file.contains('\0') {
        return Err("holds a null character, which no program can be given. Remove the character.");
    }
    if !Path::new(file).is_absolute() {
        return Err("must be the full path of the picture file, starting with its drive or root.");
    }
    Ok(())
}

fn named(config: &ServerConfig) -> Option<&str> {
    config.advanced.as_deref()?.mmproj.as_deref()
}

/// Whether two names are one environment variable.
fn same_variable(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Takes an inherited address out of a launch with a picture file.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server has the option
pub(super) fn own(
    config: &ServerConfig,
    env: &mut Vec<EnvChange>,
    inherited: &mut Vec<(String, String)>,
) {
    let before = inherited.len();
    if named(config).is_some() {
        inherited.retain(|(name, _)| !same_variable(name, ADDRESS_VARIABLE));
    }
    if inherited.len() < before {
        env.push(EnvChange::Remove(ADDRESS_VARIABLE.into()));
    }
}

/// Whether `decision` is ion's own refusal of a launch's picture file.
pub(crate) fn refused(decision: &Decision) -> bool {
    decision.is_refusal()
        && decision.source.is_none()
        && decision
            .findings
            .iter()
            .any(|finding| finding.field == FIELD)
}

/// Refuses a launch whose picture file the engine could not use, or would
/// overwrite. What its header does not settle is left to the engine.
pub(crate) async fn validate(
    resolved: &Resolved,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
    deadline: tokio::time::Instant,
) -> Result<(), Decision> {
    let Some(file) = named(config).filter(|_| resolved.engine == "llamacpp") else {
        return Ok(());
    };
    let configs: Vec<PathBuf> = resolved
        .config_files
        .iter()
        .filter(|(_, present)| *present)
        .map(|(file, _)| file.clone())
        .collect();
    let command = prepared.command.as_std();
    let words = command.get_args().map(|word| word.to_string_lossy());
    let other = another_model(words, &resolved.inherited);
    let model = (!other).then(|| PathBuf::from(&config.model_path));
    let path = PathBuf::from(file);
    let look = tokio::task::spawn_blocking(move || refusal(&path, model.as_deref(), &configs));
    let text = match tokio::time::timeout_at(deadline, look).await {
        Ok(Ok(None)) => return Ok(()),
        Ok(Ok(Some(text))) => text,
        Ok(Err(_)) | Err(_) => not_in_time(file),
    };
    Err(Decision::refuse(text.clone()).with_finding(Finding::new(FIELD, text)))
}

/// What is said of a picture file whose drive gave no answer in time.
pub(crate) fn not_in_time(file: &str) -> String {
    format!("The picture file could not be read in time: {file}. Check its drive and try again.")
}

/// What llama-server finds on this computer besides a launch's own words.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only Doctor's row for llama-server reads it
pub(crate) struct Surroundings {
    configs: Vec<PathBuf>,
    inherited: Vec<(String, String)>,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl Surroundings {
    pub(crate) fn read() -> Self {
        let configs =
            super::launch::llama_config_candidates(cfg!(windows), |name| std::env::var_os(name));
        Self {
            configs: configs.into_iter().filter(|file| file.is_file()).collect(),
            inherited: super::launch::inherited_env("llamacpp", std::env::vars_os()),
        }
    }

    /// A computer that adds nothing to a launch.
    #[cfg(all(test, not(target_os = "macos")))]
    pub(crate) fn of_nothing() -> Self {
        Self {
            configs: Vec::new(),
            inherited: Vec::new(),
        }
    }
}

/// Why a start here would refuse the picture file `file` of a setup for the
/// model at `model`, without preparing that start. `words` are the setup's
/// and Settings' Extra arguments, None when they cannot be read.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn refusal_of_setup(
    file: &str,
    model: &str,
    words: Option<&[String]>,
    around: &Surroundings,
) -> Option<String> {
    if let Err(why) = check(file) {
        return Some(format!("The picture file {why} It is {file:?}."));
    }
    let certain =
        words.is_some_and(|words| !another_model(words.iter().map(Into::into), &around.inherited));
    refusal(
        Path::new(file),
        certain.then(|| Path::new(model)),
        &around.configs,
    )
}

/// Why the engine could not use the picture file at `path`, or would
/// overwrite it. `configs` are the `config.ini` files it reads, and `model`
/// is the setup's, when the launch's words and variables let it load no other.
fn refusal(path: &Path, model: Option<&Path>, configs: &[PathBuf]) -> Option<String> {
    match configs.iter().find(|config| names_an_address(config)) {
        Some(config) => Some(format!(
            "config.ini names a picture file address, which the engine would download over the picture file. Remove its mmproj-url line. The file is {}.",
            config.display()
        )),
        // A config.ini can name another model too.
        None => problem(path, model.filter(|_| configs.is_empty())),
    }
}

/// Whether the engine takes a picture file's address from the `config.ini`
/// at `file`.
fn names_an_address(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|bytes| {
        super::model_name::config_values(&String::from_utf8_lossy(&bytes), &ADDRESS_KEYS)
            .iter()
            .any(|address| !address.is_empty())
    })
}

/// Whether a launch with these `words` and variables may load another model
/// than the one its setup names, or that one with other metadata, which can
/// give it another width.
fn another_model<'a>(
    mut words: impl Iterator<Item = Cow<'a, str>>,
    inherited: &[(String, String)],
) -> bool {
    words.any(|word| {
        let word = super::launch::as_read(&word);
        word == "--override-kv" || super::moe::alternate_model_source(&word)
    }) || inherited.iter().any(|(name, value)| {
        !value.is_empty()
            && super::moe::ALTERNATE_MODEL_VARIABLES
                .iter()
                .any(|other| same_variable(name, other))
    })
}

/// Why the engine could not use the picture file at `path` with `model`.
fn problem(path: &Path, model: Option<&Path>) -> Option<String> {
    let shown = path.display();
    let partial = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| crate::commands::models::model_file_name(name).1);
    if path.is_dir() {
        return Some(format!(
            "The picture file is a folder: {shown}. Choose the file in it."
        ));
    }
    let facts = match picture::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Some(format!(
                "The picture file is missing: {shown}. Put it back, or take it out of this setup."
            ));
        }
        Err(error) => {
            return Some(format!(
                "The picture file cannot be read ({}): {shown}. Check its drive and permissions.",
                error.kind()
            ));
        }
        Ok(_) if partial => {
            return Some(format!(
                "The picture file has not finished downloading: {shown}. Finish the download first."
            ));
        }
        Ok(Gguf::Not) => {
            return Some(format!("The picture file is not a GGUF file: {shown}. Choose the projector that came with the model, often named mmproj."));
        }
        Ok(Gguf::CutOff) => {
            return Some(format!(
                "The picture file is incomplete: {shown}. Download it again."
            ));
        }
        Ok(Gguf::Unclear) => return None,
        Ok(Gguf::Read(facts)) => facts,
    };
    if !facts.pictures && !facts.sound {
        return Some(format!("The picture file is a model, not a projector: {shown}. Choose the projector that came with the model, often named mmproj."));
    }
    let Ok(Gguf::Read(of_model)) = picture::read(model?) else {
        return None;
    };
    match (facts.width, of_model.width) {
        (Some(gives), Some(takes)) if gives != takes => Some(format!("The picture file belongs to another model: its width is {gives}, and this model's is {takes}. The file is {shown}.")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::launch::test_resolved;
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::model_context::picture::fixtures::{gguf, model, projector, Value};

    fn config(advanced: serde_json::Value) -> ServerConfig {
        serde_json::from_value(serde_json::json!({
            "model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080, "advanced": advanced,
        }))
        .unwrap()
    }

    #[test]
    fn a_blank_picture_file_is_none_and_a_named_one_must_be_a_full_path() {
        for blank in ["".into(), "  ".into(), serde_json::Value::Null] {
            let options = config(serde_json::json!({ "mmproj": blank }))
                .advanced
                .unwrap();
            assert_eq!(*options, Default::default());
        }
        let full = std::env::temp_dir().join("модель 日本 v1.gguf");
        assert_eq!(check(full.to_str().unwrap()), Ok(()));
        for bad in [
            "mmproj.gguf",
            "folder/mmproj.gguf",
            "-m",
            "https://h.invalid/x.gguf",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
        let null = format!("{}\0", full.display());
        assert!(check(&null).unwrap_err().contains("null"));
    }

    #[test]
    fn a_launch_with_a_picture_file_drops_an_inherited_address_and_any_other_keeps_it() {
        let launch = |advanced| {
            let mut resolved = test_resolved();
            let before = resolved.env.clone();
            resolved
                .inherited
                .push((ADDRESS_VARIABLE.into(), "https://h.invalid/x".into()));
            own(
                &config(advanced),
                &mut resolved.env,
                &mut resolved.inherited,
            );
            let kept = resolved
                .inherited
                .iter()
                .any(|(name, _)| name == ADDRESS_VARIABLE);
            (kept, resolved.env[before.len()..].to_vec())
        };
        assert_eq!(
            launch(serde_json::json!({"mmproj": "/m/p.gguf"})),
            (false, vec![EnvChange::Remove(ADDRESS_VARIABLE.into())])
        );
        for advanced in [serde_json::Value::Null, serde_json::json!({"seed": 1})] {
            assert_eq!(launch(advanced), (true, vec![]));
        }
    }

    /// Each file that llama-server b12110 stopped at, after loading the model.
    #[test]
    fn every_file_the_engine_would_stop_at_is_named_with_its_problem() {
        let dir = TempDir::new("picture-problem");
        let file = |name: &str, content: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            path
        };
        let whole = projector(8);
        let fits = file("model.gguf", &model(8));
        let other = file("other.gguf", &model(16));
        let good = file("mmproj модель.gguf", &whole);
        assert_eq!(problem(&good, Some(&fits)), None);
        for (path, says) in [
            (dir.path().join("gone.gguf"), "is missing"),
            (dir.path().to_path_buf(), "is a folder"),
            (file("text.gguf", b"not a model"), "is not a GGUF file"),
            (file("empty.gguf", b""), "is not a GGUF file"),
            (file("header.gguf", &whole[..60]), "is incomplete"),
            (
                file("tail.gguf", &whole[..whole.len() - 1]),
                "is incomplete",
            ),
            (file("p.gguf.part", &whole), "has not finished downloading"),
            (fits.clone(), "is a model, not a projector"),
        ] {
            let text = problem(&path, Some(&fits)).unwrap();
            assert!(
                text.starts_with(&format!("The picture file {says}")),
                "{text}"
            );
            assert!(text.contains(&path.display().to_string()), "{text}");
        }
        let text = problem(&good, Some(&other)).unwrap();
        assert!(
            text.contains("its width is 8, and this model's is 16")
                && text.contains(&good.display().to_string()),
            "{text}"
        );
    }

    /// Doctor's answer is the start's, without the start: the same words,
    /// variables and config.ini switch the comparison with the model off.
    #[test]
    fn a_setups_file_is_judged_without_its_start_as_the_start_judges_it() {
        let dir = TempDir::new("picture-setup");
        let file = |name: &str, content: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            path.to_string_lossy().into_owned()
        };
        let of_another = file("mmproj.gguf", &projector(8));
        let model = file("model.gguf", &model(16));
        let gone = dir.path().join("gone.gguf").to_string_lossy().into_owned();
        let around = |configs: &[&str], variable: Option<&str>| Surroundings {
            configs: configs.iter().map(PathBuf::from).collect(),
            inherited: variable
                .map(|name| (name.to_string(), "x".to_string()))
                .into_iter()
                .collect(),
        };
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let nothing = around(&[], None);
        let judged = |file: &str, extra: Option<&[String]>, around: &Surroundings| {
            refusal_of_setup(file, &model, extra, around)
        };
        let plain = words(&["--jinja"]);
        let text = judged(&of_another, Some(&plain), &nothing).unwrap();
        assert!(text.contains("belongs to another model"), "{text}");
        let quiet = file("config.ini", b"jinja = true");
        for (extra, around) in [
            (None, around(&[], None)),
            (
                Some(words(&["--override_kv", "a=int:1"])),
                around(&[], None),
            ),
            (Some(words(&["-hf", "o/r"])), around(&[], None)),
            (Some(plain.clone()), around(&[], Some("LLAMA_ARG_HF_REPO"))),
            (Some(plain.clone()), around(&[&quiet], None)),
        ] {
            assert_eq!(
                judged(&of_another, extra.as_deref(), &around),
                None,
                "{extra:?}"
            );
            // What the file itself shows is still said.
            let text = judged(&gone, extra.as_deref(), &around).unwrap();
            assert!(text.starts_with("The picture file is missing"), "{text}");
        }
        let address = file("address.ini", b"mmproj-url = https://h.invalid/x");
        let text = judged(&of_another, Some(&plain), &around(&[&address], None)).unwrap();
        assert!(
            text.contains("mmproj-url") && text.contains(&address),
            "{text}"
        );
        let text = judged("mmproj.gguf", Some(&plain), &nothing).unwrap();
        assert!(
            text.starts_with("The picture file must be the full path")
                && text.contains("\"mmproj.gguf\""),
            "{text}"
        );
    }

    #[test]
    fn what_the_headers_do_not_settle_is_left_to_the_engine() {
        let dir = TempDir::new("picture-unsettled");
        let file = |name: &str, content: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            path
        };
        let other = file("other.gguf", &model(16));
        // Another model may be loaded, the model is gone, or its header is unclear.
        let good = file("good.gguf", &projector(8));
        assert_eq!(problem(&good, None), None);
        assert_eq!(problem(&good, Some(&dir.path().join("gone.gguf"))), None);
        let mut newer = projector(8);
        newer[4] = 9;
        assert_eq!(problem(&good, Some(&file("newer.gguf", &newer))), None);
        assert_eq!(problem(&file("newer-p.gguf", &newer), Some(&other)), None);
        // A kind of projector ion does not know, and one for sound.
        for encoder in ["clip.has_vision_encoder", "clip.has_audio_encoder"] {
            let unknown = gguf(
                &[
                    (encoder, Value::On),
                    ("clip.projector_type", Value::Text("new")),
                ],
                &[("mm.2.weight", &[2, 8])],
            );
            assert_eq!(problem(&file("unknown.gguf", &unknown), Some(&other)), None);
        }
    }

    #[test]
    fn a_config_ini_with_an_address_is_seen_where_the_engine_reads_one() {
        let dir = TempDir::new("picture-ini");
        let file = dir.path().join("config.ini");
        let named = |text: &str| {
            std::fs::write(&file, text).unwrap();
            names_an_address(&file)
        };
        for text in [
            "mmproj-url = https://h.invalid/x",
            "mmu = https://h.invalid/x",
            "LLAMA_ARG_MMPROJ_URL = https://h.invalid/x",
            "[*]\nmmproj-url = https://h.invalid/x",
        ] {
            assert!(named(text), "{text:?}");
        }
        for text in [
            "",
            "mmproj-url =",
            "mmproj = /m/p.gguf",
            "no-mmproj = true",
            "[m]\nmmproj-url = https://h.invalid/x",
            // The later of the two names counts, even when blank.
            "mmproj-url = https://h.invalid/x\nmmu =",
        ] {
            assert!(!named(text), "{text:?}");
        }
    }
}
