//! Rule and scenario edits: validate, persist to `vulna.toml`, then swap into
//! the engine and the player.

use std::{
    collections::BTreeMap,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{Mutex, broadcast};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};
use vulna_core::{
    Engine, Playback, Player, RuleConfig, RuleError, RuleSet, ScenarioConfig, ScenarioError,
    scenario::{self, presets},
};

use crate::{
    error::ApiError,
    transfer::{self, Bundle},
    types::ServerMessage,
};

/// What Vulna keeps in `vulna.toml`: the Rack's rules and the user's scenarios.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub rules: Vec<RuleConfig>,
    pub scenarios: Vec<ScenarioConfig>,
}

#[derive(Debug)]
pub struct ConfigStore {
    engine: Arc<Engine>,
    player: Arc<Player>,
    path: Option<PathBuf>,
    hub: broadcast::Sender<ServerMessage>,
    scenarios: RwLock<Arc<Vec<ScenarioConfig>>>,
    /// Rules and scenarios as they were last read from or written to `path`;
    /// `None` while the file does not exist. Held for the whole edit, so the
    /// file, the engine and the player change together.
    on_disk: Mutex<Option<Saved>>,
}

impl ConfigStore {
    /// The engine's current rules and `scenarios` are taken to be what `path`
    /// holds, since that is where they were loaded from.
    #[must_use]
    pub fn new(
        engine: Arc<Engine>,
        player: Arc<Player>,
        scenarios: Vec<ScenarioConfig>,
        path: Option<PathBuf>,
        hub: broadcast::Sender<ServerMessage>,
    ) -> Self {
        let on_disk = path.as_deref().filter(|p| p.exists()).map(|_| Saved {
            rules: engine.rules().configs().to_vec(),
            scenarios: scenarios.clone(),
        });
        Self {
            engine,
            player,
            path,
            hub,
            scenarios: RwLock::new(Arc::new(scenarios)),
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

    #[must_use]
    pub fn scenarios(&self) -> Arc<Vec<ScenarioConfig>> {
        Arc::clone(
            &self
                .scenarios
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The user scenario or preset `id`, with the Rack rules it uses. Waits for
    /// an edit in progress, so the two belong together.
    pub async fn bundle(&self, id: &str) -> Result<Bundle, ApiError> {
        let _edits = self.on_disk.lock().await;
        Ok(transfer::bundle(&self.find(id)?, &self.rules()))
    }

    /// The user scenario or preset `id`.
    pub fn find(&self, id: &str) -> Result<ScenarioConfig, ApiError> {
        presets::get(id)
            .cloned()
            .or_else(|| self.scenarios().iter().find(|s| s.id == id).cloned())
            .ok_or_else(|| ApiError::not_found(format!("no scenario with id `{id}`")))
    }

    fn saved(&self) -> Saved {
        Saved {
            rules: self.rules(),
            scenarios: self.scenarios().to_vec(),
        }
    }

    /// Starts the user scenario or preset `id`. Edits wait for it, so the
    /// player never starts a version an edit has already replaced.
    pub async fn start(
        &self,
        id: &str,
        at_ms: Option<u64>,
        looping: Option<bool>,
    ) -> Result<Playback, ApiError> {
        let _edits = self.on_disk.lock().await;
        let scenario = self.find(id)?;
        Ok(self.player.start(scenario, at_ms, looping)?)
    }

    /// Applies `edit` to a copy of the current rules and scenarios. The result
    /// is checked and written to disk before it goes live; if either step
    /// fails, nothing changes.
    ///
    /// The edit runs on its own task, so a client that disconnects halfway cannot
    /// leave the file saved but the engine unchanged.
    pub async fn update<T, F>(self: &Arc<Self>, edit: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Saved) -> Result<T, ApiError> + Send + 'static,
    {
        let this = Arc::clone(self);
        tokio::spawn(async move { this.apply(edit).await })
            .await
            .map_err(|e| ApiError::internal(format!("saving the change failed: {e}")))?
    }

    async fn apply<T>(
        &self,
        edit: impl FnOnce(&mut Saved) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let mut on_disk = self.on_disk.lock().await;
        let current = self.saved();
        let mut saved = current.clone();
        let out = edit(&mut saved)?;
        if saved == current {
            return Ok(out);
        }
        let rules_changed = saved.rules != current.rules;
        let set = RuleSet::new(saved.rules.clone()).map_err(|e| match e {
            RuleError::DuplicateId(id) => {
                ApiError::conflict(format!("rule `{id}` already exists")).at(Some("id"), None)
            }
            other => ApiError::invalid(other.to_string()).at(other.field(), None),
        })?;
        scenario::validate_all(&saved.scenarios, &set).map_err(|e| match e {
            ScenarioError::DuplicateId(id) => {
                ApiError::conflict(format!("scenario `{id}` already exists")).at(Some("id"), None)
            }
            ScenarioError::MissingRule {
                scenario,
                block,
                rule,
            } if rules_changed => ApiError::conflict(format!(
                "rule `{rule}` is used by scenario `{scenario}` (block {block}); take it out of the scenario first"
            )),
            other => {
                let (field, block) = (other.field(), other.block());
                ApiError::invalid(other.to_string()).at(field, block)
            }
        })?;

        if let Some(path) = self.path.clone() {
            let what = match (rules_changed, saved.scenarios != current.scenarios) {
                (true, true) => "rules and scenarios",
                (true, false) => "rules",
                _ => "scenarios",
            };
            let expected = on_disk.clone();
            let snapshot = saved.clone();
            tokio::task::spawn_blocking(move || persist(&path, expected.as_ref(), &snapshot))
                .await
                .map_err(|e| ApiError::internal(format!("saving failed: {e}")))?
                .map_err(|e| match e {
                    PersistError::Diverged(_) | PersistError::ReadOnly(_) => {
                        ApiError::conflict(e.to_string())
                    }
                    other => ApiError::internal(format!("failed to save {what}: {other}")),
                })?;
            *on_disk = Some(saved.clone());
        }

        if rules_changed {
            self.engine.replace_rules(set);
            let _ = self.hub.send(ServerMessage::Rules {
                rules: saved.rules.clone(),
            });
        }
        if saved.scenarios != current.scenarios {
            *self
                .scenarios
                .write()
                .unwrap_or_else(PoisonError::into_inner) = Arc::new(saved.scenarios.clone());
            let _ = self.hub.send(ServerMessage::Scenarios {
                scenarios: saved.scenarios.clone(),
            });
        }
        let renamed = renamed(&current.scenarios, &saved.scenarios);
        self.player.refresh(
            &saved.scenarios,
            renamed
                .as_ref()
                .map(|(old, new)| (old.as_str(), new.as_str())),
            rules_changed,
        );
        Ok(out)
    }
}

/// The `(old, new)` ids when the only change to the list's ids is one
/// scenario taking a new id in its place.
fn renamed(before: &[ScenarioConfig], after: &[ScenarioConfig]) -> Option<(String, String)> {
    if before.len() != after.len() {
        return None;
    }
    let mut changed = before
        .iter()
        .zip(after)
        .filter(|(old, new)| old.id != new.id);
    let (old, new) = changed.next()?;
    changed
        .next()
        .is_none()
        .then(|| (old.id.clone(), new.id.clone()))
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
    #[error("failed to serialize: {0}")]
    Serialize(#[from] toml::ser::Error),
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A list of tables `vulna.toml` holds for Vulna to edit.
trait Section: Serialize + DeserializeOwned + PartialEq + Clone {
    const KEY: &'static str;
    fn id(&self) -> &str;
}

impl Section for RuleConfig {
    const KEY: &'static str = "rule";
    fn id(&self) -> &str {
        &self.id
    }
}

impl Section for ScenarioConfig {
    const KEY: &'static str = "scenario";
    fn id(&self) -> &str {
        &self.id
    }
}

/// Replaces the `[[rule]]` and `[[scenario]]` tables in `path` with `saved`.
///
/// Everything else in the file (comments, upstreams, formatting) is kept, and so
/// is the exact text of every rule and scenario that did not change. `expected`
/// is what the caller believes the file holds (`None`: the file should not
/// exist yet); if the file says otherwise, it was edited by hand and nothing is
/// written. Symlinks are followed and the file's permissions are kept. The new
/// content is written to a temporary file, synced and renamed over the old one.
pub fn persist(path: &Path, expected: Option<&Saved>, saved: &Saved) -> Result<(), PersistError> {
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

    let empty = Saved::default();
    let expected = expected.unwrap_or(&empty);
    let rules = take_section::<RuleConfig>(&mut doc);
    let scenarios = take_section::<ScenarioConfig>(&mut doc);
    if !on_file_is(&rules, &expected.rules) {
        return Err(PersistError::Diverged(format!(
            "the rules in {shown} were changed outside Vulna"
        )));
    }
    if !on_file_is(&scenarios, &expected.scenarios) {
        return Err(PersistError::Diverged(format!(
            "the scenarios in {shown} were changed outside Vulna"
        )));
    }

    // toml_edit renders tables by their document position. Kept tables still
    // carry their old positions and fresh ones carry positions from a scratch
    // document, so number them again, after everything else in the file.
    let mut position = next_position(doc.as_table());
    put_section(&mut doc, &rules, &saved.rules, &mut position)?;
    put_section(&mut doc, &scenarios, &saved.scenarios, &mut position)?;

    write_atomically(&target, doc.to_string().as_bytes(), permissions)?;
    Ok(())
}

/// Removes `T`'s tables from `doc`, each with what it parses to.
fn take_section<T: Section>(doc: &mut DocumentMut) -> Vec<(Option<T>, Table)> {
    doc.remove(T::KEY)
        .and_then(|item| item.into_array_of_tables().ok())
        .map(|tables| {
            tables
                .into_iter()
                .map(|table| (parse_table(&table), table))
                .collect()
        })
        .unwrap_or_default()
}

fn on_file_is<T: Section>(existing: &[(Option<T>, Table)], expected: &[T]) -> bool {
    existing.len() == expected.len()
        && existing
            .iter()
            .zip(expected)
            .all(|((parsed, _), want)| parsed.as_ref() == Some(want))
}

/// Writes `items` as `T`'s tables at the end of `doc`, reusing the text of
/// `existing` tables that did not change.
fn put_section<T: Section>(
    doc: &mut DocumentMut,
    existing: &[(Option<T>, Table)],
    items: &[T],
    position: &mut isize,
) -> Result<(), PersistError> {
    if items.is_empty() {
        return Ok(());
    }
    let rendered = toml::to_string(&BTreeMap::from([(T::KEY, items)]))?
        .parse::<DocumentMut>()
        .map_err(|e| PersistError::Parse(format!("generated {} tables", T::KEY), e))?;
    let fresh = rendered
        .get(T::KEY)
        .and_then(Item::as_array_of_tables)
        .map(|a| a.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_default();

    let mut out = ArrayOfTables::new();
    for (item, fresh) in items.iter().zip(fresh) {
        let unchanged = existing.iter().find(|(old, _)| old.as_ref() == Some(item));
        let mut table = if let Some((_, unchanged)) = unchanged {
            unchanged.clone()
        } else {
            // An edited table is rewritten, but keeps the comment above it.
            let mut fresh = fresh;
            let previous = existing
                .iter()
                .find(|(old, _)| old.as_ref().is_some_and(|old| old.id() == item.id()));
            if let Some(prefix) = previous.and_then(|(_, t)| t.decor().prefix().cloned()) {
                fresh.decor_mut().set_prefix(prefix);
            }
            fresh
        };
        renumber(&mut table, position);
        out.push(table);
    }
    // Separate the section from what comes before with a blank line, keeping
    // any comment that sits directly above its first table.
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
    doc.insert(T::KEY, Item::ArrayOfTables(out));
    Ok(())
}

/// Gives `table` and the tables inside it (`[rule.header]`,
/// `[[scenario.block]]`) consecutive positions from `position` on.
fn renumber(table: &mut Table, position: &mut isize) {
    table.set_position(Some(*position));
    *position += 1;
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(sub) => renumber(sub, position),
            Item::ArrayOfTables(array) => {
                for sub in array.iter_mut() {
                    renumber(sub, position);
                }
            }
            _ => {}
        }
    }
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

/// Reads one of `T`'s tables. It is rendered inside a document of its own,
/// because a detached table prints its subtables (`[rule.header]`) without the
/// parent's name.
fn parse_table<T: Section>(table: &Table) -> Option<T> {
    let mut doc = DocumentMut::new();
    let mut array = ArrayOfTables::new();
    array.push(table.clone());
    doc.insert(T::KEY, Item::ArrayOfTables(array));
    let mut one: BTreeMap<String, Vec<T>> = toml::from_str(&doc.to_string()).ok()?;
    let mut items = one.remove(T::KEY)?;
    (items.len() == 1).then(|| items.remove(0))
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

    fn persist_rules(
        path: &Path,
        expected: Option<&[RuleConfig]>,
        rules: &[RuleConfig],
    ) -> Result<(), PersistError> {
        let expected = expected.map(|rules| Saved {
            rules: rules.to_vec(),
            scenarios: Vec::new(),
        });
        let saved = Saved {
            rules: rules.to_vec(),
            scenarios: Vec::new(),
        };
        persist(path, expected.as_ref(), &saved)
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

        persist_rules(&path, Some(&before), &[rule("new")]).unwrap();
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

        persist_rules(&path, Some(&[rule("new")]), &[]).unwrap();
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

        persist_rules(&path, Some(&before), &before).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let mut rules = before.clone();
        rules[1].module = Module::Error {
            status: 502,
            body: None,
        };
        rules.push(rule("new"));
        persist_rules(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# slow feed for the demo"), "{text}");
        assert!(text.contains("id = \"slow\" # keep me"), "{text}");
        assert!(text.contains("header = { name = \"x\" }"), "{text}");
        assert!(!text.contains("and me"), "{text}");
        assert!(text.contains("\n\n[[rule]]\nid = \"boom\""), "{text}");
        assert_eq!(rules_in(&path), rules);

        let before = rules.clone();
        rules.swap(0, 1);
        persist_rules(&path, Some(&before), &rules).unwrap();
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
        persist_rules(&path, Some(&before), &rules).unwrap();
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
        persist_rules(&path, Some(&before), &before).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# the slow one\n[[rule]]"), "{text}");

        let mut rules = before.clone();
        rules[0].module = Module::Latency {
            delay_ms: 20,
            jitter_ms: 0,
        };
        persist_rules(&path, Some(&before), &rules).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# the slow one\n[[rule]]"), "{text}");
        assert_eq!(rules_in(&path), rules);
    }

    #[test]
    fn creates_the_file_when_missing() {
        let dir = temp_dir("fresh");
        let path = dir.0.join("vulna.toml");
        persist_rules(&path, None, &[rule("a"), rule("b")]).unwrap();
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
            persist_rules(&path, Some(&[]), &[rule("a")]),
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
        persist_rules(&path, None, &[rule("a")]).unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[[rule]]\nid = \"handmade\"\nmodule = \"latency\"\ndelay_ms = 5\n");
        std::fs::write(&path, &text).unwrap();

        let err = persist_rules(&path, Some(&[rule("a")]), &[rule("b")]).unwrap_err();
        assert!(matches!(err, PersistError::Diverged(_)), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

        std::fs::remove_file(&path).unwrap();
        let err = persist_rules(&path, Some(&[rule("a")]), &[rule("b")]).unwrap_err();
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

        persist_rules(&link, Some(&[]), &[rule("a")]).unwrap();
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
            persist_rules(&link, Some(&[rule("a")]), &[]),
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
        persist_rules(&path, None, &[rule("a")]).unwrap();
        assert_eq!(std::fs::read_to_string(&precious).unwrap(), "precious");
    }

    #[test]
    fn scenarios_keep_their_text_and_come_after_the_rules() {
        let dir = temp_dir("scenarios");
        let path = dir.0.join("vulna.toml");
        let original = "seed = 1\n\n[[rule]]\nid = \"slow\"\nmodule = \"latency\"\ndelay_ms = 10\n\n# the tunnel\n[[scenario]]\nid = \"tunnel\" # keep me\nloop = true\n\n[[scenario.block]]\ntrack = \"network\"\nstart_ms = 0\nduration_ms = 10\nmodule = \"offline\" # and me\n\n[[scenario]]\nid = \"edit-me\"\n\n[[scenario.block]]\ntrack = \"api\"\nstart_ms = 0\nduration_ms = 10\nrules = [\"slow\"]\n";
        std::fs::write(&path, original).unwrap();
        let before = Config::load(&path).unwrap();
        let before = Saved {
            rules: before.rules,
            scenarios: before.scenarios,
        };
        persist(&path, Some(&before), &before).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let mut after = before.clone();
        after.scenarios[1].looping = true;
        after.scenarios[1].blocks[0].start_ms = 5;
        after.rules.push(rule("new"));
        persist(&path, Some(&before), &after).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("id = \"tunnel\" # keep me"), "{text}");
        assert!(text.contains("module = \"offline\" # and me"), "{text}");
        assert!(text.contains("# the tunnel\n[[scenario]]"), "{text}");
        let new_rule = text.find("id = \"new\"").unwrap();
        let edited = text.find("id = \"edit-me\"").unwrap();
        assert!(new_rule < text.find("id = \"tunnel\"").unwrap(), "{text}");
        assert!(
            text[edited..].contains("[[scenario.block]]\ntrack = \"api\"\nstart_ms = 5"),
            "{text}"
        );
        let config = Config::load(&path).unwrap();
        assert_eq!(config.rules, after.rules);
        assert_eq!(config.scenarios, after.scenarios);

        let mut text = text;
        text = text.replace("start_ms = 5", "start_ms = 6");
        std::fs::write(&path, &text).unwrap();
        let err = persist(&path, Some(&after), &before).unwrap_err();
        assert!(matches!(err, PersistError::Diverged(_)), "{err}");
        assert!(err.to_string().contains("scenarios"), "{err}");
    }
}
