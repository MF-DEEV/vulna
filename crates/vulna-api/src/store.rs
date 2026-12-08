//! Rule edits: validate, persist to `vulna.toml`, then swap into the engine.

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::Serialize;
use tokio::sync::{Mutex, broadcast};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};
use vulna_core::{Engine, RuleConfig, RuleError, RuleSet};

use crate::{error::ApiError, types::ServerMessage};

#[derive(Debug)]
pub struct RuleStore {
    engine: Arc<Engine>,
    path: Option<PathBuf>,
    hub: broadcast::Sender<ServerMessage>,
    /// Rules as they were last read from or written to `path`; `None` while the
    /// file does not exist. Held for the whole edit, so the file and the engine
    /// change together.
    on_disk: Mutex<Option<Vec<RuleConfig>>>,
}

impl RuleStore {
    /// The engine's current rules are taken to be what `path` holds, since that
    /// is where they were loaded from.
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        path: Option<PathBuf>,
        hub: broadcast::Sender<ServerMessage>,
    ) -> Self {
        let on_disk = path
            .as_deref()
            .filter(|p| p.exists())
            .map(|_| engine.rules().configs().to_vec());
        Self {
            engine,
            path,
            hub,
            on_disk: Mutex::new(on_disk),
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
    ///
    /// The edit runs on its own task, so a client that disconnects halfway cannot
    /// leave the file saved but the engine unchanged.
    pub async fn update<T, F>(self: &Arc<Self>, edit: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Vec<RuleConfig>) -> Result<T, ApiError> + Send + 'static,
    {
        let this = Arc::clone(self);
        tokio::spawn(async move { this.apply(edit).await })
            .await
            .map_err(|e| ApiError::internal(format!("rule update failed: {e}")))?
    }

    async fn apply<T>(
        &self,
        edit: impl FnOnce(&mut Vec<RuleConfig>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let mut on_disk = self.on_disk.lock().await;
        let current = self.rules();
        let mut rules = current.clone();
        let out = edit(&mut rules)?;
        if rules == current {
            return Ok(out);
        }
        let set = RuleSet::new(rules.clone()).map_err(|e| match e {
            RuleError::DuplicateId(id) => ApiError::conflict(format!("rule `{id}` already exists")),
            other => ApiError::invalid(other.to_string()),
        })?;

        if let Some(path) = self.path.clone() {
            let expected = on_disk.clone();
            let snapshot = rules.clone();
            tokio::task::spawn_blocking(move || persist(&path, expected.as_deref(), &snapshot))
                .await
                .map_err(|e| ApiError::internal(format!("saving rules failed: {e}")))?
                .map_err(|e| match e {
                    PersistError::Diverged(_) | PersistError::ReadOnly(_) => {
                        ApiError::conflict(e.to_string())
                    }
                    other => ApiError::internal(format!("failed to save rules: {other}")),
                })?;
            *on_disk = Some(rules.clone());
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
    #[error("{0}; restart Vulna to load the file, or undo the change")]
    Diverged(String),
    #[error("{0} is read-only")]
    ReadOnly(String),
    #[error("failed to serialize rules: {0}")]
    Serialize(#[from] toml::ser::Error),
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replaces the `[[rule]]` tables in `path` with `rules`.
///
/// Everything else in the file (comments, upstreams, formatting) is kept, and so
/// is the exact text of every rule that did not change. `expected` is what the
/// caller believes the file's rules are (`None`: the file should not exist yet);
/// if the file says otherwise, it was edited by hand and nothing is written.
/// Symlinks are followed and the file's permissions are kept. The new content is
/// written to a temporary file, synced and renamed over the old one.
pub fn persist(
    path: &Path,
    expected: Option<&[RuleConfig]>,
    rules: &[RuleConfig],
) -> Result<(), PersistError> {
    #[derive(Serialize)]
    struct Rules<'a> {
        rule: &'a [RuleConfig],
    }

    let shown = path.display().to_string();
    let target = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e.into()),
    };
    let (mut doc, permissions) = match std::fs::read_to_string(&target) {
        Ok(text) => {
            let doc = text
                .parse::<DocumentMut>()
                .map_err(|e| PersistError::Parse(shown.clone(), e))?;
            let permissions = std::fs::metadata(&target)?.permissions();
            if permissions.readonly() {
                return Err(PersistError::ReadOnly(shown));
            }
            (doc, Some(permissions))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if expected.is_some() {
                return Err(PersistError::Diverged(format!(
                    "{shown} was deleted while Vulna was running"
                )));
            }
            (DocumentMut::new(), None)
        }
        Err(e) => return Err(e.into()),
    };

    let existing: Vec<(Option<RuleConfig>, Table)> = doc
        .remove("rule")
        .and_then(|item| item.into_array_of_tables().ok())
        .map(|tables| {
            tables
                .into_iter()
                .map(|table| (parse_rule_table(&table), table))
                .collect()
        })
        .unwrap_or_default();
    let on_file: Option<Vec<RuleConfig>> = existing.iter().map(|(rule, _)| rule.clone()).collect();
    if on_file.as_deref() != Some(expected.unwrap_or_default()) {
        return Err(PersistError::Diverged(format!(
            "the rules in {shown} were changed outside Vulna"
        )));
    }

    if !rules.is_empty() {
        let rendered = toml::to_string(&Rules { rule: rules })?
            .parse::<DocumentMut>()
            .map_err(|e| PersistError::Parse("generated rules".into(), e))?;
        let fresh = rendered
            .get("rule")
            .and_then(Item::as_array_of_tables)
            .map(|a| a.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default();

        // toml_edit renders tables by their document position. Kept tables still
        // carry their old positions and fresh ones carry positions from the scratch
        // document, so number them again, after everything else in the file.
        let mut position = next_position(doc.as_table());
        let mut out = ArrayOfTables::new();
        for (rule, fresh) in rules.iter().zip(fresh) {
            let unchanged = existing.iter().find(|(old, _)| old.as_ref() == Some(rule));
            let mut table = if let Some((_, unchanged)) = unchanged {
                unchanged.clone()
            } else {
                // An edited rule is rewritten, but keeps the comment above it.
                let mut fresh = fresh;
                let previous = existing
                    .iter()
                    .find(|(old, _)| old.as_ref().is_some_and(|old| old.id == rule.id));
                if let Some(prefix) = previous.and_then(|(_, t)| t.decor().prefix().cloned()) {
                    fresh.decor_mut().set_prefix(prefix);
                }
                fresh
            };
            table.set_position(Some(position));
            position += 1;
            for (_, item) in table.iter_mut() {
                if let Some(sub) = item.as_table_mut() {
                    sub.set_position(Some(position));
                    position += 1;
                }
            }
            out.push(table);
        }
        // Separate the rules from what comes before with a blank line, keeping
        // any comment that sits directly above the first rule.
        if let Some(first) = out.get_mut(0)
            && !doc.as_table().is_empty()
        {
            let prefix = first
                .decor()
                .prefix()
                .and_then(|p| p.as_str())
                .unwrap_or_default()
                .to_owned();
            if !prefix.starts_with('\n') {
                first.decor_mut().set_prefix(format!("\n{prefix}"));
            }
        }
        doc.insert("rule", Item::ArrayOfTables(out));
    }

    write_atomically(&target, doc.to_string().as_bytes(), permissions)?;
    Ok(())
}

fn write_atomically(
    target: &Path,
    contents: &[u8],
    permissions: Option<std::fs::Permissions>,
) -> io::Result<()> {
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty());
    let name = target
        .file_name()
        .map_or_else(|| "vulna.toml".into(), |n| n.to_string_lossy());
    let tmp_name = format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let tmp = dir.map_or_else(|| PathBuf::from(&tmp_name), |d| d.join(&tmp_name));

    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(contents)?;
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        std::fs::rename(&tmp, target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return result;
    }
    // Make the rename itself durable. Not every platform can sync a directory.
    #[cfg(unix)]
    if let Ok(dir) = std::fs::File::open(dir.unwrap_or_else(|| Path::new("."))) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Reads one `[[rule]]` table. It is rendered inside a document of its own,
/// because a detached table prints its subtables (`[rule.header]`) without the
/// parent's name.
fn parse_rule_table(table: &Table) -> Option<RuleConfig> {
    #[derive(serde::Deserialize)]
    struct One {
        rule: Vec<RuleConfig>,
    }

    let mut doc = DocumentMut::new();
    let mut array = ArrayOfTables::new();
    array.push(table.clone());
    doc.insert("rule", Item::ArrayOfTables(array));
    let mut one: One = toml::from_str(&doc.to_string()).ok()?;
    (one.rule.len() == 1).then(|| one.rule.remove(0))
}

/// One past the highest table position in `table`, searched recursively.
fn next_position(table: &Table) -> isize {
    let mut next = table.position().map_or(0, |p| p + 1);
    for (_, item) in table {
        match item {
            Item::Table(sub) => next = next.max(next_position(sub)),
            Item::ArrayOfTables(array) => {
                for sub in array {
                    next = next.max(next_position(sub));
                }
            }
            _ => {}
        }
    }
    next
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

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("vulna-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn rules_in(path: &Path) -> Vec<RuleConfig> {
        Config::load(path).unwrap().rules
    }

    #[test]
    fn keeps_comments_and_other_sections() {
        let dir = temp_dir("keep");
        let path = dir.0.join("vulna.toml");
        std::fs::write(
            &path,
            "# team config\nseed = 7\n\n[[upstream]]\nname = \"api\" # main API\nurl = \"http://localhost:3000\"\n\n[panel]\nlisten = \"127.0.0.1:9000\"\n\n[[rule]]\nid = \"old\"\nmodule = \"latency\"\ndelay_ms = 10\n",
        )
        .unwrap();
        let before = rules_in(&path);

        persist(&path, Some(&before), &[rule("new")]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# team config"), "{text}");
        assert!(text.contains("# main API"), "{text}");
        assert!(!text.contains("\"old\""), "{text}");
        let rule_at = text.find("[[rule]]").unwrap();
        assert!(text.find("[panel]").unwrap() < rule_at, "{text}");
        assert!(text.find("[[upstream]]").unwrap() < rule_at, "{text}");
        assert!(text.contains("\n\n[[rule]]"), "{text}");

        let config = Config::from_toml(&text).unwrap();
        assert_eq!(config.seed, Some(7));
        assert_eq!(config.upstreams[0].name, "api");
        assert_eq!(config.rules, [rule("new")]);

        persist(&path, Some(&[rule("new")]), &[]).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.rules, Vec::new());
        assert_eq!(config.upstreams.len(), 1);
    }

    #[test]
    fn unchanged_rules_keep_their_text() {
        let dir = temp_dir("comments");
        let path = dir.0.join("vulna.toml");
        let original = "seed = 1\n\n# slow feed for the demo\n[[rule]]\nid = \"slow\" # keep me\nmodule = \"latency\"\ndelay_ms = 10\nheader = { name = \"x\" }\n\n[[rule]]\nid = \"boom\"\nmodule = \"error\"\nstatus = 500 # and me, until edited\n";
        std::fs::write(&path, original).unwrap();
        let before = rules_in(&path);

        persist(&path, Some(&before), &before).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let mut rules = before.clone();
        rules[1].module = Module::Error {
            status: 502,
            body: None,
        };
        rules.push(rule("new"));
        persist(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# slow feed for the demo"), "{text}");
        assert!(text.contains("id = \"slow\" # keep me"), "{text}");
        assert!(text.contains("header = { name = \"x\" }"), "{text}");
        assert!(!text.contains("and me"), "{text}");
        assert!(text.contains("\n\n[[rule]]\nid = \"boom\""), "{text}");
        assert_eq!(rules_in(&path), rules);

        let before = rules.clone();
        rules.swap(0, 1);
        persist(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# keep me"), "{text}");
        assert_eq!(rules_in(&path), rules);
    }

    #[test]
    fn an_edited_rule_keeps_the_comment_above_it() {
        let dir = temp_dir("edited-comment");
        let path = dir.0.join("vulna.toml");
        std::fs::write(
            &path,
            "seed = 1\n\n# slow feed for the demo\n[[rule]]\nid = \"slow\"\nmodule = \"latency\"\ndelay_ms = 10\n",
        )
        .unwrap();
        let before = rules_in(&path);
        let mut rules = before.clone();
        rules[0].module = Module::Latency {
            delay_ms: 200,
            jitter_ms: 0,
        };
        persist(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("# slow feed for the demo\n[[rule]]"),
            "{text}"
        );
        assert!(text.contains("delay_ms = 200"), "{text}");
    }

    #[test]
    fn a_comment_right_above_the_first_rule_survives() {
        let dir = temp_dir("first-comment");
        let path = dir.0.join("vulna.toml");
        let original = "seed = 1\n# the slow one\n[[rule]]\nid = \"slow\"\nmodule = \"latency\"\ndelay_ms = 10\n";
        std::fs::write(&path, original).unwrap();
        let before = rules_in(&path);
        persist(&path, Some(&before), &before).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# the slow one\n[[rule]]"), "{text}");

        let mut rules = before.clone();
        rules[0].module = Module::Latency {
            delay_ms: 20,
            jitter_ms: 0,
        };
        persist(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# the slow one\n[[rule]]"), "{text}");
        assert_eq!(rules_in(&path), rules);
    }

    #[test]
    fn creates_the_file_when_missing() {
        let dir = temp_dir("fresh");
        let path = dir.0.join("vulna.toml");
        persist(&path, None, &[rule("a"), rule("b")]).unwrap();
        assert_eq!(rules_in(&path).len(), 2);
        let leftovers: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn refuses_to_overwrite_a_broken_file() {
        let dir = temp_dir("broken");
        let path = dir.0.join("vulna.toml");
        std::fs::write(&path, "this is = = not toml").unwrap();
        assert!(matches!(
            persist(&path, Some(&[]), &[rule("a")]),
            Err(PersistError::Parse(..))
        ));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "this is = = not toml"
        );
    }

    #[test]
    fn refuses_to_drop_rules_edited_by_hand() {
        let dir = temp_dir("diverged");
        let path = dir.0.join("vulna.toml");
        persist(&path, None, &[rule("a")]).unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[[rule]]\nid = \"handmade\"\nmodule = \"latency\"\ndelay_ms = 5\n");
        std::fs::write(&path, &text).unwrap();

        let err = persist(&path, Some(&[rule("a")]), &[rule("b")]).unwrap_err();
        assert!(matches!(err, PersistError::Diverged(_)), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

        std::fs::remove_file(&path).unwrap();
        let err = persist(&path, Some(&[rule("a")]), &[rule("b")]).unwrap_err();
        assert!(err.to_string().contains("was deleted"), "{err}");
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinks_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("symlink");
        let real = dir.0.join("real.toml");
        let link = dir.0.join("vulna.toml");
        std::fs::write(&real, "seed = 1\n").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();

        persist(&link, Some(&[]), &[rule("a")]).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(rules_in(&real), [rule("a")]);
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(matches!(
            persist(&link, Some(&[rule("a")]), &[]),
            Err(PersistError::ReadOnly(_))
        ));
        assert_eq!(rules_in(&real), [rule("a")]);
    }

    #[test]
    fn leaves_unrelated_temp_files_alone() {
        let dir = temp_dir("tmpname");
        let path = dir.0.join("vulna.toml");
        let precious = dir.0.join("vulna.toml.tmp");
        std::fs::write(&precious, "precious").unwrap();
        persist(&path, None, &[rule("a")]).unwrap();
        assert_eq!(std::fs::read_to_string(&precious).unwrap(), "precious");
    }
}
