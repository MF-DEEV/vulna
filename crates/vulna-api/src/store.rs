//! Rule edits: validate, persist to `vulna.toml`, then swap into the engine.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::Serialize;
use tokio::sync::{Mutex, broadcast};
use toml_edit::DocumentMut;
use vulna_core::{Engine, RuleConfig, RuleError, RuleSet};

use crate::{error::ApiError, types::ServerMessage};

#[derive(Debug)]
pub struct RuleStore {
    engine: Arc<Engine>,
    path: Option<PathBuf>,
    hub: broadcast::Sender<ServerMessage>,
    /// Serializes edits so the file and the engine never disagree.
    lock: Mutex<()>,
}

impl RuleStore {
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        path: Option<PathBuf>,
        hub: broadcast::Sender<ServerMessage>,
    ) -> Self {
        Self {
            engine,
            path,
            hub,
            lock: Mutex::new(()),
        }
    }

    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[must_use]
    pub fn rules(&self) -> Vec<RuleConfig> {
        self.engine.rules().configs().to_vec()
    }

    /// Applies `edit` to a copy of the current rules. The result is compiled and
    /// written to disk before it goes live; if either step fails, nothing changes.
    pub async fn update<T>(
        &self,
        edit: impl FnOnce(&mut Vec<RuleConfig>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let _guard = self.lock.lock().await;
        let mut rules = self.rules();
        let out = edit(&mut rules)?;
        let set = RuleSet::new(rules.clone()).map_err(|e| match e {
            RuleError::DuplicateId(id) => ApiError::conflict(format!("rule `{id}` already exists")),
            other => ApiError::invalid(other.to_string()),
        })?;

        if let Some(path) = self.path.clone() {
            let snapshot = rules.clone();
            tokio::task::spawn_blocking(move || persist(&path, &snapshot))
                .await
                .map_err(|e| ApiError::internal(format!("saving rules panicked: {e}")))?
                .map_err(|e| ApiError::internal(format!("failed to save rules: {e}")))?;
        }

        self.engine.replace_rules(set);
        let _ = self.hub.send(ServerMessage::Rules { rules });
        Ok(out)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PersistError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{0} is not valid TOML, refusing to overwrite it: {1}")]
    Parse(String, toml_edit::TomlError),
    #[error("failed to serialize rules: {0}")]
    Serialize(#[from] toml::ser::Error),
}

/// Replaces the `[[rule]]` tables in `path`, keeping everything else (comments,
/// upstreams, formatting) as it was. Creates the file if needed. The write goes
/// through a temporary file and a rename, so a crash never leaves half a config.
pub fn persist(path: &Path, rules: &[RuleConfig]) -> Result<(), PersistError> {
    #[derive(Serialize)]
    struct Rules<'a> {
        rule: &'a [RuleConfig],
    }

    let mut doc = match std::fs::read_to_string(path) {
        Ok(text) => text
            .parse::<DocumentMut>()
            .map_err(|e| PersistError::Parse(path.display().to_string(), e))?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => DocumentMut::new(),
        Err(e) => return Err(e.into()),
    };

    doc.remove("rule");
    if !rules.is_empty() {
        let rendered = toml::to_string(&Rules { rule: rules })?
            .parse::<DocumentMut>()
            .map_err(|e| PersistError::Parse("generated rules".into(), e))?;
        if let Some(mut item) = rendered.as_table().get("rule").cloned() {
            let separate = !doc.as_table().is_empty();
            if let (true, Some(first)) = (
                separate,
                item.as_array_of_tables_mut().and_then(|a| a.get_mut(0)),
            ) {
                first.decor_mut().set_prefix("\n");
            }
            doc.insert("rule", item);
        }
    }

    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, doc.to_string())?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use vulna_core::{Config, Module, Percent};

    use super::*;

    fn rule(id: &str) -> RuleConfig {
        RuleConfig {
            id: id.into(),
            enabled: true,
            method: Some("GET".into()),
            path: "/api/**".into(),
            header: Some(vulna_core::HeaderMatch {
                name: "x-beta".into(),
                value: Some("1".into()),
            }),
            probability: Percent::new(25.0).unwrap(),
            module: Module::Error {
                status: 503,
                body: None,
            },
        }
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vulna-store-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn keeps_comments_and_other_sections() {
        let dir = temp_dir();
        let path = dir.join("keep.toml");
        std::fs::write(
            &path,
            "# team config\nseed = 7\n\n[[upstream]]\nname = \"api\" # main API\nurl = \"http://localhost:3000\"\n\n[[rule]]\nid = \"old\"\nmodule = \"latency\"\ndelay_ms = 10\n",
        )
        .unwrap();

        persist(&path, &[rule("new")]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# team config"), "{text}");
        assert!(text.contains("# main API"), "{text}");
        assert!(!text.contains("\"old\""), "{text}");
        assert!(text.contains("\n\n[[rule]]"), "{text}");

        let config = Config::from_toml(&text).unwrap();
        assert_eq!(config.seed, Some(7));
        assert_eq!(config.upstreams[0].name, "api");
        assert_eq!(config.rules, [rule("new")]);

        persist(&path, &[]).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.rules, Vec::new());
        assert_eq!(config.upstreams.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_the_file_when_missing() {
        let dir = temp_dir();
        let path = dir.join("fresh.toml");
        persist(&path, &[rule("a"), rule("b")]).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.rules.len(), 2);
        assert!(!dir.join("fresh.toml.tmp").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_to_overwrite_a_broken_file() {
        let dir = temp_dir();
        let path = dir.join("broken.toml");
        std::fs::write(&path, "this is = = not toml").unwrap();
        assert!(matches!(
            persist(&path, &[rule("a")]),
            Err(PersistError::Parse(..))
        ));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "this is = = not toml"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
