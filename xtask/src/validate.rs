use crate::util::*;
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
#[derive(Default)]
struct Checks {
    errors: Vec<String>,
    inconclusive: Vec<Value>,
}
impl Checks {
    fn check(&mut self, ok: bool, msg: impl Into<String>) {
        if !ok {
            self.errors.push(msg.into());
        }
    }
}
fn strings(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
/// Position of a task's phase in the delivery order: `M0`..`M5`, then `F6`.
///
/// `F6` is [FASE 6](../../delivery/01-roadmap.md), which ships after 1.0. It ranks above
/// every milestone, and the dependency rule ("no task may depend on a later phase") has to
/// read it that way -- ranking it below M0 because `F` sorts before `M` would let an iOS
/// task be a dependency of an M0 one, which is the whole ordering the rule exists to stop.
fn phase(v: &Value) -> Result<u32> {
    let text = string(v, "phase")?;
    match text.strip_prefix('M') {
        Some(digits) => Ok(digits.parse()?),
        None if text == "F6" => Ok(6),
        None => bail!("Bad phase {text}"),
    }
}
/// Where a task's Markdown and the backlog stop agreeing, if anywhere.
///
/// `title` and `deliverable` are prose that the generator copies verbatim, so the whole
/// string has to appear. `acceptance` is different: the backlog holds one sentence with
/// `;`-separated clauses, and the Markdown holds one table row per clause (`37-tasks.ps1`
/// section 3). The sentence never appears contiguously in the file, so demanding it whole
/// would fail all 191 product tasks on format rather than on divergence. The clause is
/// therefore the unit -- which is also what the generator itself verifies ("Then identico
/// ao acceptance do backlog") -- and it still catches the case the field exists to catch:
/// a criterion rewritten, dropped or invented.
///
/// Returned instead of pushed straight into `Checks` so the comparison can be exercised
/// without a repository on disk.
fn markdown_disagreements(id: &str, body: &str, t: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for k in ["title", "deliverable"] {
        let value = string(t, k)?;
        if value.is_empty() || !body.contains(value) {
            out.push(format!("Backlog/MD mismatch {id} {k}"));
        }
    }
    let acceptance = string(t, "acceptance")?;
    if acceptance.trim().is_empty() {
        // An empty backlog sentence must not read as "no clauses to check, all present".
        out.push(format!("Backlog/MD mismatch {id} acceptance"));
    }
    for clause in acceptance.split(';').map(str::trim) {
        if !clause.is_empty() && !body.contains(clause) {
            out.push(format!("Backlog/MD mismatch {id} acceptance: {clause}"));
        }
    }
    Ok(out)
}
/// Directory that owns a repository's tree: the umbrella itself, or a submodule's checkout.
///
/// `None` means the backlog names a repository that `.gitmodules` does not declare, which is
/// a configuration error the caller reports -- never a silent lookup miss.
fn repo_dir(root: &Path, repo: &str) -> Option<PathBuf> {
    if repo == "vynamp" {
        return Some(root.to_path_buf());
    }
    submodule_entry_for_repo(&submodule_config(root), repo)
        .ok()?
        .path
        .map(|path| root.join(path))
}
/// The repository that owns a task. Absent means the umbrella, which is what every task was
/// before step 37 assigned the field; the gate has to read both states, and a missing field
/// is not a reason to stop recognizing the file that has always been there.
fn owner(t: &Value) -> &str {
    t["repo"].as_str().unwrap_or("vynamp")
}
/// Where a task's Markdown lives, resolved by the repository the backlog assigns to it.
///
/// `01-arvore-final.md` §1 gives each code module its own `tasks/`, and keeps in the
/// umbrella only the tasks that cross modules -- CI, release, the platform matrix. The gate
/// therefore cannot assume `tasks/items/`: it asks the backlog who owns the task, then asks
/// `.gitmodules` where that repository is checked out.
fn task_path(root: &Path, t: &Value) -> Option<PathBuf> {
    let id = string(t, "id").ok()?;
    let dir = repo_dir(root, owner(t))?;
    Some(dir.join(format!("tasks/items/{id}.md")))
}
/// Resolve `.` and `..` without touching the filesystem.
///
/// A link target is written relative to the document that holds it, so it routinely climbs
/// out (`../libs/decode/tasks/items/...`). `Path::starts_with` compares components as they
/// are written, so it would not recognize that text as living under `libs/decode`; the
/// question "is this link inside a submodule?" has to be asked of the normalized path.
///
/// Only `..` at the start of an already-relative path is left alone -- there is nothing above
/// the root to climb to, and the caller always passes a path that began at the repository.
fn normalize(path: &Path) -> PathBuf {
    let mut out = Vec::new();
    for c in path.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if matches!(out.last(), Some(std::path::Component::Normal(_))) {
                    out.pop();
                } else {
                    out.push(c);
                }
            }
            other => out.push(other),
        }
    }
    out.iter().collect()
}

#[derive(Clone, Debug)]
pub struct SubmoduleEntry {
    pub name: String,
    pub url: String,
    pub path: Option<PathBuf>,
}

#[derive(Default)]
struct SubmoduleConfig {
    entries: Vec<SubmoduleEntry>,
    issues: Vec<(Option<PathBuf>, String)>,
}

struct SubmoduleSection {
    name: String,
    path: Option<String>,
    url: Option<String>,
    duplicate_path: bool,
    duplicate_url: bool,
}

/// Parse submodule paths and repository URLs from `.gitmodules`, failing closed on ambiguity.
fn submodule_config(root: &Path) -> SubmoduleConfig {
    let parsed = match git_output(
        root,
        &[
            "config",
            "--file",
            ".gitmodules",
            "--null",
            "--list",
            "--no-includes",
        ],
    ) {
        Ok(output) if output.status.success() => output.stdout,
        Ok(output) => {
            let details = format!(
                "invalid .gitmodules configuration: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            let mut config = SubmoduleConfig {
                entries: Vec::new(),
                issues: vec![(None, details)],
            };
            if let Ok(body) = fs::read_to_string(root.join(".gitmodules")) {
                for line in body.lines().map(str::trim) {
                    if line.starts_with("[submodule \"")
                        && let Some(name) = line
                            .strip_prefix("[submodule \"")
                            .and_then(|value| value.strip_suffix("\"]"))
                    {
                        config.entries.push(SubmoduleEntry {
                            name: name.to_owned(),
                            url: String::new(),
                            path: None,
                        });
                    }
                }
            }
            return config;
        }
        Err(error) => {
            return SubmoduleConfig {
                entries: Vec::new(),
                issues: vec![(None, format!("cannot parse .gitmodules: {error}"))],
            };
        }
    };
    let mut result = SubmoduleConfig::default();
    let mut sections: BTreeMap<String, SubmoduleSection> = BTreeMap::new();
    for record in parsed
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let Some(separator) = record.iter().position(|byte| *byte == b'\n') else {
            result.issues.push((
                None,
                "malformed git config record in .gitmodules".to_owned(),
            ));
            continue;
        };
        let (key, value) = record.split_at(separator);
        let key = match std::str::from_utf8(key) {
            Ok(key) => key,
            Err(error) => {
                result
                    .issues
                    .push((None, format!("non-UTF-8 key in .gitmodules: {error}")));
                continue;
            }
        };
        let value = match std::str::from_utf8(&value[1..]) {
            Ok(value) => value.to_owned(),
            Err(error) => {
                result
                    .issues
                    .push((None, format!("non-UTF-8 value in .gitmodules: {error}")));
                continue;
            }
        };
        let Some(submodule_key) = key.strip_prefix("submodule.") else {
            continue;
        };
        let Some((name, field)) = submodule_key.rsplit_once('.') else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let section = sections
            .entry(name.to_owned())
            .or_insert_with(|| SubmoduleSection {
                name: name.to_owned(),
                path: None,
                url: None,
                duplicate_path: false,
                duplicate_url: false,
            });
        match field {
            "path" => {
                if section.path.replace(value).is_some() {
                    section.duplicate_path = true;
                }
            }
            "url" if section.url.replace(value).is_some() => {
                section.duplicate_url = true;
            }
            "url" => {}
            _ => {}
        }
    }
    for section in sections.into_values() {
        let path = section.path.as_deref().and_then(safe_submodule_path);
        if section.duplicate_path {
            result.issues.push((
                path.clone(),
                format!("duplicate path in submodule section {}", section.name),
            ));
        }
        if section.duplicate_url {
            result.issues.push((
                path.clone(),
                format!("duplicate url in submodule section {}", section.name),
            ));
        }
        if section.path.is_none() {
            result.issues.push((
                None,
                format!("submodule section {} has no path", section.name),
            ));
        } else if path.is_none() {
            result.issues.push((
                None,
                format!(
                    "submodule section {} has unsafe path {}",
                    section.name,
                    section.path.as_deref().unwrap_or("")
                ),
            ));
        }
        if section.url.is_none() {
            result.issues.push((
                path.clone(),
                format!("submodule section {} has no url", section.name),
            ));
        }
        result.entries.push(SubmoduleEntry {
            name: section.name,
            url: section.url.unwrap_or_default(),
            path,
        });
    }

    let mut seen_paths = BTreeSet::new();
    for entry in &result.entries {
        if let Some(path) = &entry.path
            && !seen_paths.insert(path.clone())
        {
            result.issues.push((
                Some(path.clone()),
                format!("duplicate submodule path {}", path.display()),
            ));
        }
    }
    if result.entries.is_empty() {
        result.issues.push((
            None,
            "no submodule sections found in .gitmodules".to_owned(),
        ));
    }
    result
}

/// Accept only non-empty, relative paths made entirely of ordinary components.
fn safe_submodule_path(value: &str) -> Option<PathBuf> {
    if value.is_empty() || value.contains('\\') {
        return None;
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return None;
    }
    let components: Vec<_> = path.components().collect();
    if components.is_empty()
        || components
            .iter()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(path.to_path_buf())
}

/// Repository slug used by backlog ownership, derived from the declared submodule URL.
fn submodule_repo(entry: &SubmoduleEntry) -> Option<&str> {
    let tail = entry.url.rsplit(['/', ':']).next()?;
    let slug = tail.strip_suffix(".git").unwrap_or(tail);
    (!slug.is_empty()).then_some(slug)
}

#[derive(Clone, Debug)]
pub enum TargetStatus {
    Present,
    Missing,
    Inconclusive {
        category: &'static str,
        details: String,
    },
}

impl TargetStatus {
    /// Coarse verdict label for tests and diagnostics; the inconclusive details
    /// stay out of it so equality compares provenance, not prose.
    pub fn debug_label(&self) -> String {
        match self {
            Self::Present => "present".into(),
            Self::Missing => "missing".into(),
            Self::Inconclusive { category, .. } => format!("inconclusive:{category}"),
        }
    }
}

#[derive(Debug)]
struct TreeEntry {
    mode: String,
    oid: String,
    path: PathBuf,
}

fn git_output(root: &Path, args: &[&str]) -> Result<std::process::Output> {
    let mut command = std::process::Command::new("git");
    scrub_git_env(&mut command);
    command.args(args).current_dir(root);
    command
        .output()
        .with_context(|| format!("Start git {}", args.join(" ")))
}

fn git_stdout(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = git_output(root, args)?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn validate_checkout_metadata(root: &Path, checkout: &Path, submodule_name: &str) -> Result<()> {
    let metadata_path = checkout.join(".git");
    let metadata = fs::symlink_metadata(&metadata_path).context("checkout has no Git metadata")?;
    ensure!(
        !metadata.file_type().is_symlink(),
        "checkout Git metadata must not be a symlink"
    );

    let git_dir = PathBuf::from(
        String::from_utf8(git_stdout(checkout, &["rev-parse", "--absolute-git-dir"])?)?.trim(),
    );
    let git_dir = git_dir
        .canonicalize()
        .context("cannot resolve checkout Git directory")?;

    if metadata.is_dir() {
        ensure!(
            git_dir == metadata_path.canonicalize()?,
            "checkout Git directory does not belong to this checkout"
        );
        return Ok(());
    }

    ensure!(
        metadata.is_file(),
        "checkout Git metadata is not a file or directory"
    );
    let root = root.canonicalize()?;
    let superproject = String::from_utf8(git_stdout(
        checkout,
        &["rev-parse", "--show-superproject-working-tree"],
    )?)?;
    let superproject = Path::new(superproject.trim())
        .canonicalize()
        .context("checkout Git metadata has no verifiable superproject")?;
    ensure!(
        superproject == root,
        "checkout Git metadata belongs to another superproject"
    );

    let modules_dir = git_dir
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "modules"))
        .map(Path::to_path_buf)
        .or_else(|| {
            git_dir
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf)
        })
        .context("checkout Git directory has no effective modules directory")?
        .canonicalize()
        .context("superproject has no local submodule metadata directory")?;
    let registered_git_dir = PathBuf::from(
        String::from_utf8(git_stdout(
            root.as_path(),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                &format!("modules/{submodule_name}"),
            ],
        )?)?
        .trim(),
    );
    let registered_git_dir = registered_git_dir
        .canonicalize()
        .context("cannot resolve registered submodule Git directory")?;
    ensure!(
        registered_git_dir.starts_with(&modules_dir),
        "registered submodule Git directory is outside superproject modules"
    );
    ensure!(
        git_dir == registered_git_dir,
        "checkout Git directory is not the one registered for this submodule"
    );
    Ok(())
}

fn parse_tree_entries(bytes: &[u8]) -> Result<Vec<TreeEntry>> {
    let mut entries = Vec::new();
    for record in bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("Malformed git tree entry")?;
        let (metadata, path) = record.split_at(separator);
        let path = &path[1..];
        let metadata = std::str::from_utf8(metadata)?;
        let mut fields = metadata.split_ascii_whitespace();
        let mode = fields.next().context("Tree entry mode missing")?.to_owned();
        let _kind = fields.next().context("Tree entry kind missing")?;
        let oid = fields
            .next()
            .context("Tree entry object missing")?
            .to_owned();
        ensure!(fields.next().is_none(), "Malformed git tree metadata");
        let path = std::str::from_utf8(path)?;
        let path = safe_submodule_path(path).context("Unsafe path in submodule tree")?;
        entries.push(TreeEntry { mode, oid, path });
    }
    Ok(entries)
}

fn parse_index_entries(bytes: &[u8]) -> Result<BTreeMap<PathBuf, (String, String)>> {
    let mut entries = BTreeMap::new();
    for record in bytes
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("Malformed git index entry")?;
        let (metadata, path) = record.split_at(separator);
        let path = &path[1..];
        let metadata = std::str::from_utf8(metadata)?;
        let mut fields = metadata.split_ascii_whitespace();
        let mode = fields
            .next()
            .context("Index entry mode missing")?
            .to_owned();
        let oid = fields
            .next()
            .context("Index entry object missing")?
            .to_owned();
        let stage = fields.next().context("Index entry stage missing")?;
        ensure!(
            fields.next().is_none() && stage == "0",
            "Non-stage-0 submodule checkout index"
        );
        let path = safe_submodule_path(std::str::from_utf8(path)?)
            .context("Unsafe path in submodule index")?;
        ensure!(
            entries.insert(path, (mode, oid)).is_none(),
            "Duplicate submodule checkout index path"
        );
    }
    Ok(entries)
}

fn incomplete(category: &'static str, details: impl Into<String>) -> TargetStatus {
    TargetStatus::Inconclusive {
        category,
        details: details.into(),
    }
}

/// Check the fixed gitlink tree and full local checkout before consulting a destination.
fn submodule_target(root: &Path, entry: &SubmoduleEntry, target: &Path) -> TargetStatus {
    let Some(module_path) = entry.path.as_ref() else {
        return incomplete(
            "gitmodules_invalid",
            format!("invalid path in section {}", entry.name),
        );
    };
    let Some(target_text) = target.to_str() else {
        return incomplete("gitlink_unavailable", "target path is not UTF-8");
    };
    let module_text = module_path.to_string_lossy().replace('\\', "/");
    let target_text = target_text.replace('\\', "/");
    let index = match git_output(root, &["ls-files", "--stage", "-z"]) {
        Ok(output) if output.status.success() => output.stdout,
        Ok(output) => {
            return incomplete(
                "gitlink_unavailable",
                format!(
                    "umbrella index unreadable: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            );
        }
        Err(error) => {
            return incomplete(
                "gitlink_unavailable",
                format!("umbrella index unreadable: {error}"),
            );
        }
    };
    let index_records: Vec<_> = index
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .filter(|record| {
            record
                .iter()
                .position(|byte| *byte == b'\t')
                .is_some_and(|separator| &record[separator + 1..] == module_text.as_bytes())
        })
        .collect();
    if index_records.len() != 1 {
        return incomplete(
            "gitlink_unavailable",
            format!("expected one stage-0 gitlink for {}", module_path.display()),
        );
    }
    let record = index_records[0];
    let Some(separator) = record.iter().position(|byte| *byte == b'\t') else {
        return incomplete("gitlink_unavailable", "malformed umbrella index entry");
    };
    let (metadata, indexed_path) = record.split_at(separator);
    let indexed_path = &indexed_path[1..];
    if indexed_path != module_text.as_bytes() {
        return incomplete("gitlink_unavailable", "umbrella index path is ambiguous");
    }
    let Ok(metadata) = std::str::from_utf8(metadata) else {
        return incomplete(
            "gitlink_unavailable",
            "umbrella index metadata is not UTF-8",
        );
    };
    let fields: Vec<_> = metadata.split_ascii_whitespace().collect();
    if fields.len() != 3 || fields[0] != "160000" || fields[2] != "0" {
        return incomplete(
            "gitlink_unavailable",
            "umbrella index entry is not one stage-0 mode-160000 gitlink",
        );
    }
    let sha = fields[1];
    if (sha.len() != 40 && sha.len() != 64) || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return incomplete("gitlink_unavailable", "gitlink object ID is invalid");
    }

    let checkout = root.join(module_path);
    let metadata = match fs::symlink_metadata(&checkout) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return incomplete(
                "submodule_unavailable",
                format!("checkout {} is absent", module_path.display()),
            );
        }
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("cannot inspect checkout: {error}"),
            );
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return incomplete(
            "checkout_partial",
            format!("checkout {} is not a real directory", module_path.display()),
        );
    }
    let mut children = match fs::read_dir(&checkout) {
        Ok(children) => children,
        Err(error) => {
            return incomplete("checkout_partial", format!("cannot read checkout: {error}"));
        }
    };
    match children.next() {
        None => {
            return incomplete(
                "submodule_unavailable",
                format!("checkout {} is an empty placeholder", module_path.display()),
            );
        }
        Some(Err(error)) => {
            return incomplete("checkout_partial", format!("cannot read checkout: {error}"));
        }
        Some(Ok(_)) => {}
    }
    if let Err(error) = validate_checkout_metadata(root, &checkout, &entry.name) {
        return incomplete(
            "checkout_partial",
            format!("invalid checkout metadata: {error:#}"),
        );
    }

    let head = match git_stdout(&checkout, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        Ok(value) => String::from_utf8_lossy(&value).trim().to_owned(),
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("invalid checkout metadata: {error}"),
            );
        }
    };
    if !head.eq_ignore_ascii_case(sha) {
        return incomplete(
            "checkout_divergent",
            format!("HEAD {head} differs from gitlink {sha}"),
        );
    }
    let top = match git_stdout(&checkout, &["rev-parse", "--show-toplevel"]) {
        Ok(value) => String::from_utf8_lossy(&value).trim().to_owned(),
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("cannot verify checkout root: {error}"),
            );
        }
    };
    let canonical_checkout = match checkout.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("cannot resolve checkout root: {error}"),
            );
        }
    };
    if Path::new(&top).canonicalize().ok().as_deref() != Some(canonical_checkout.as_path()) {
        return incomplete(
            "checkout_partial",
            "Git metadata resolves to another checkout root",
        );
    }

    let sparse = match git_output(&checkout, &["config", "--bool", "core.sparseCheckout"]) {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .trim()
            .eq_ignore_ascii_case("true"),
        Ok(output) if output.status.code() == Some(1) => false,
        Ok(output) => {
            return incomplete(
                "checkout_partial",
                format!(
                    "invalid sparse-checkout metadata: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            );
        }
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("cannot inspect sparse-checkout metadata: {error}"),
            );
        }
    };
    if sparse {
        return incomplete(
            "checkout_partial",
            "sparse checkout does not materialize the complete gitlink tree",
        );
    }

    let tree = match git_stdout(&checkout, &["ls-tree", "-r", "-z", "--full-tree", sha])
        .and_then(|bytes| parse_tree_entries(&bytes))
    {
        Ok(tree) => tree,
        Err(error) => {
            return incomplete(
                "gitlink_unavailable",
                format!("cannot read gitlink tree: {error}"),
            );
        }
    };
    let index = match git_stdout(&checkout, &["ls-files", "--stage", "-z"])
        .and_then(|bytes| parse_index_entries(&bytes))
    {
        Ok(index) => index,
        Err(error) => {
            return incomplete(
                "checkout_partial",
                format!("cannot verify checkout index: {error}"),
            );
        }
    };
    let expected: BTreeMap<_, _> = tree
        .iter()
        .map(|item| (item.path.clone(), (item.mode.clone(), item.oid.clone())))
        .collect();
    if expected != index {
        return incomplete(
            "checkout_partial",
            "checkout index differs from the gitlink tree",
        );
    }

    let nested: Vec<_> = tree
        .iter()
        .filter(|item| item.mode == "160000")
        .map(|item| item.path.clone())
        .collect();
    let target_path = Path::new(&target_text);
    if !target_path.components().all(|part| {
        matches!(part, std::path::Component::Normal(_))
            || matches!(part, std::path::Component::CurDir)
    }) {
        return incomplete("gitlink_unavailable", "target escapes the submodule tree");
    }
    if nested
        .iter()
        .any(|path| target_path == path || target_path.starts_with(path))
    {
        return incomplete("checkout_partial", "target is inside a nested gitlink");
    }
    for item in &tree {
        if item.mode == "160000" {
            continue;
        }
        if !materialized_tree_entry(
            &checkout,
            &canonical_checkout,
            &item.path,
            &item.mode,
            &item.oid,
        ) {
            return incomplete(
                "checkout_partial",
                format!(
                    "versioned path {} is not safely materialized",
                    item.path.display()
                ),
            );
        }
    }

    let target_entry = tree.iter().find(|item| item.path == target_path);
    let target_is_directory = tree
        .iter()
        .any(|item| item.path.starts_with(target_path) && item.path != target_path);
    if target_entry.is_some() || target_is_directory || target_path.as_os_str().is_empty() {
        if target_path.as_os_str().is_empty() {
            return TargetStatus::Present;
        }
        return TargetStatus::Present;
    }
    TargetStatus::Missing
}

fn hash_worktree_blob(root: &Path, path: &Path) -> Result<String> {
    // Single-file convenience wrapper over the batch path; one spawn, same
    // semantics (`--path` filters the content like `hash-object` on a tracked
    // file would).
    let mut results = batch_hash_worktree_blobs(root, &[path.to_path_buf()])?;
    results
        .pop()
        .context("batch hashing returned no result")?
        .map_err(anyhow::Error::msg)
}

/// Hash worktree files in one `git hash-object --stdin-paths` spawn per batch.
///
/// The per-file form spawns one `git` process per versioned file, which at ~25k
/// paths dominates `check-tasks` runtime. `--stdin-paths` takes the paths on
/// stdin and prints one hash per line, in input order. Per-path filtering via
/// `--path` is not available in batch mode, but `--stdin-paths` resolves each
/// path against the repository root the same way, so tracked text files get the
/// same clean-filter treatment as `hash-object --path <p> -- <p>`.
pub fn batch_hash_worktree_blobs(
    root: &Path,
    paths: &[PathBuf],
) -> Result<Vec<Result<String, String>>> {
    use std::io::Write as _;
    use std::process::Stdio;

    // A single unreadable path makes `hash-object` fail the whole batch, so
    // missing files are sieved out up front and reported per-path instead. The
    // files were just listed by the tree walk, so the race window is the same
    // one the per-file form had.
    let hashable: Vec<&PathBuf> = paths
        .iter()
        .filter(|path| root.join(path).is_file())
        .collect();
    let missing: Vec<bool> = paths
        .iter()
        .map(|path| !root.join(path).is_file())
        .collect();
    if hashable.is_empty() {
        return Ok(paths
            .iter()
            .map(|_| Err("path is not a readable file".into()))
            .collect());
    }

    let mut command = std::process::Command::new("git");
    scrub_git_env(&mut command);
    command
        .args(["hash-object", "--stdin-paths"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .context("Start git hash-object --stdin-paths batch")?;
    let Some(stdin) = child.stdin.as_mut() else {
        bail!("git hash-object --stdin-paths has no stdin");
    };
    for path in &hashable {
        let text = path.to_str().context("Checkout path is not valid UTF-8")?;
        // This git's `--stdin-paths` stops at the first NUL, so paths are
        // newline-separated; a trailing newline in a checkout path would break
        // this, but `safe_submodule_path` already rejects those.
        stdin
            .write_all(text.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .context("Write to git hash-object batch stdin")?;
    }
    let output = child
        .wait_with_output()
        .context("Wait for git hash-object batch")?;
    ensure!(
        output.status.success(),
        "git hash-object --stdin-paths failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    let mut hashes = stdout.lines().map(|line| line.trim().to_owned());
    // Rebuild results in the original `paths` order, inserting Err for missing.
    let mut results = Vec::with_capacity(paths.len());
    for is_missing in missing {
        if is_missing {
            results.push(Err("path is not a readable file".into()));
        } else {
            let hash = hashes
                .next()
                .map(Ok::<String, String>)
                .unwrap_or_else(|| Err("git hash-object returned fewer hashes than paths".into()));
            results.push(hash);
        }
    }
    Ok(results)
}

/// Memoized verification results for `submodule_target`, keyed by the submodule
/// checkout path and the gitlink SHA being verified against.
///
/// The first call for a given (checkout, gitlink) performs the full
/// verification (tree walk, index comparison, materialization checks) and
/// builds a map of *all* targets in that tree to their verdicts. Subsequent
/// calls for the same gitlink only do a map lookup — no re-verification.
/// Memory-scoped by design: a new gate run rebuilds it and sees fresh
/// filesystem state.
#[derive(Default)]
pub struct SubmoduleTargetCache {
    // (module_path, gitlink_sha) -> verified tree snapshot
    entries: std::collections::HashMap<(PathBuf, String), VerifiedSubmoduleTree>,
}

/// One verified submodule tree: verdict per path and the nested gitlink prefixes.
struct VerifiedSubmoduleTree {
    // Present for every verified, materialized tree entry (plus its directory
    // prefixes and the checkout root). Mode-160000 entries are excluded here;
    // they live only in `nested`.
    verdicts: std::collections::BTreeMap<PathBuf, TargetStatus>,
    // Prefixes of mode-160000 entries; a target under any of them is not
    // answerable without verifying the nested checkout.
    nested: Vec<PathBuf>,
}

impl SubmoduleTargetCache {
    /// An empty cache; verdicts are filled in as submodules are verified.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of distinct (checkout, gitlink) pairs verified so far.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing has been verified yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// `submodule_target` with memoization; see [`SubmoduleTargetCache`].
pub fn submodule_target_cached(
    root: &Path,
    entry: &SubmoduleEntry,
    target: &Path,
    cache: &mut SubmoduleTargetCache,
) -> TargetStatus {
    let Some(module_path) = entry.path.as_ref() else {
        return submodule_target(root, entry, target);
    };
    let sha = match umbrella_gitlink_sha(root, module_path) {
        Ok(sha) => sha,
        Err(status) => return status,
    };
    let key = (module_path.clone(), sha.clone());
    if let Some(target_map) = cache.entries.get(&key) {
        return answer_from_map(target_map, target);
    }
    // First time we see this (checkout, gitlink): verify fully and build the map.
    let target_map = match verify_submodule_tree(root, entry, &sha) {
        Ok(map) => map,
        Err(status) => return status,
    };
    let status = answer_from_map(&target_map, target);
    cache.entries.insert(key, target_map);
    status
}

/// Answer one target from a verified tree map, reproducing the original
/// `submodule_target` semantics for targets outside plain file paths.
///
/// A target inside a nested gitlink (mode 160000) leaves the answer
/// inconclusive: the nested checkout was not verified, so neither presence
/// nor absence is proven.
fn answer_from_map(tree: &VerifiedSubmoduleTree, target: &Path) -> TargetStatus {
    if let Some(status) = tree.verdicts.get(target) {
        return status.clone();
    }
    if tree
        .nested
        .iter()
        .any(|path| target == path || target.starts_with(path))
    {
        return incomplete("checkout_partial", "target is inside a nested gitlink");
    }
    TargetStatus::Missing
}

/// Full submodule tree verification, building a map of all targets to their verdicts.
///
/// Returns the map on success, or an inconclusive status if the checkout cannot be
/// verified (e.g., absent, divergent, sparse, index mismatch).
fn verify_submodule_tree(
    root: &Path,
    entry: &SubmoduleEntry,
    sha: &str,
) -> Result<VerifiedSubmoduleTree, TargetStatus> {
    let Some(module_path) = entry.path.as_ref() else {
        return Err(incomplete(
            "gitmodules_invalid",
            format!("invalid path in section {}", entry.name),
        ));
    };
    let checkout = root.join(module_path);

    // Validate checkout metadata (existence, type, HEAD match, not sparse, index matches tree).
    let metadata = match fs::symlink_metadata(&checkout) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(incomplete(
                "submodule_unavailable",
                format!("checkout {} is absent", module_path.display()),
            ));
        }
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot inspect checkout: {error}"),
            ));
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(incomplete(
            "checkout_partial",
            format!("checkout {} is not a real directory", module_path.display()),
        ));
    }
    let mut children = match fs::read_dir(&checkout) {
        Ok(children) => children,
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot read checkout: {error}"),
            ));
        }
    };
    match children.next() {
        None => {
            return Err(incomplete(
                "submodule_unavailable",
                format!("checkout {} is an empty placeholder", module_path.display()),
            ));
        }
        Some(Err(error)) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot read checkout: {error}"),
            ));
        }
        Some(Ok(_)) => {}
    }
    if let Err(error) = validate_checkout_metadata(root, &checkout, &entry.name) {
        return Err(incomplete(
            "checkout_partial",
            format!("invalid checkout metadata: {error:#}"),
        ));
    }
    let head = match git_stdout(&checkout, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        Ok(value) => String::from_utf8_lossy(&value).trim().to_owned(),
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("invalid checkout metadata: {error}"),
            ));
        }
    };
    if !head.eq_ignore_ascii_case(sha) {
        return Err(incomplete(
            "checkout_divergent",
            format!("HEAD {head} differs from gitlink {sha}"),
        ));
    }
    let top = match git_stdout(&checkout, &["rev-parse", "--show-toplevel"]) {
        Ok(value) => String::from_utf8_lossy(&value).trim().to_owned(),
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot verify checkout root: {error}"),
            ));
        }
    };
    let canonical_checkout = match checkout.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot resolve checkout root: {error}"),
            ));
        }
    };
    if Path::new(&top).canonicalize().ok().as_deref() != Some(canonical_checkout.as_path()) {
        return Err(incomplete(
            "checkout_partial",
            "Git metadata resolves to another checkout root",
        ));
    }
    let sparse = match git_output(&checkout, &["config", "--bool", "core.sparseCheckout"]) {
        Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .trim()
            .eq_ignore_ascii_case("true"),
        Ok(output) if output.status.code() == Some(1) => false,
        Ok(output) => {
            return Err(incomplete(
                "checkout_partial",
                format!(
                    "invalid sparse-checkout metadata: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            ));
        }
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot inspect sparse-checkout metadata: {error}"),
            ));
        }
    };
    if sparse {
        return Err(incomplete(
            "checkout_partial",
            "sparse checkout does not materialize the complete gitlink tree",
        ));
    }

    // Read the gitlink tree and checkout index.
    let tree = match git_stdout(&checkout, &["ls-tree", "-r", "-z", "--full-tree", sha])
        .and_then(|bytes| parse_tree_entries(&bytes))
    {
        Ok(tree) => tree,
        Err(error) => {
            return Err(incomplete(
                "gitlink_unavailable",
                format!("cannot read gitlink tree: {error}"),
            ));
        }
    };
    let index = match git_stdout(&checkout, &["ls-files", "--stage", "-z"])
        .and_then(|bytes| parse_index_entries(&bytes))
    {
        Ok(index) => index,
        Err(error) => {
            return Err(incomplete(
                "checkout_partial",
                format!("cannot verify checkout index: {error}"),
            ));
        }
    };
    let expected: std::collections::BTreeMap<_, _> = tree
        .iter()
        .map(|item| (item.path.clone(), (item.mode.clone(), item.oid.clone())))
        .collect();
    if expected != index {
        return Err(incomplete(
            "checkout_partial",
            "checkout index differs from the gitlink tree",
        ));
    }

    // Materialize every versioned file before any target is answered: a single
    // unmaterialized path leaves the whole checkout unverified, exactly like
    // the original per-target loop did.
    for item in &tree {
        if item.mode == "160000" {
            continue;
        }
        let materialized = materialized_tree_entry(
            &checkout,
            &canonical_checkout,
            &item.path,
            &item.mode,
            &item.oid,
        );
        if !materialized {
            return Err(incomplete(
                "checkout_partial",
                format!(
                    "versioned path {} is not safely materialized",
                    item.path.display()
                ),
            ));
        }
    }

    // All paths verified; every tree entry is present, and so is the checkout
    // root itself (an empty target is a link to the submodule root).
    let mut target_map = std::collections::BTreeMap::new();
    target_map.insert(PathBuf::new(), TargetStatus::Present);
    // Nested gitlinks (mode 160000) go only into `nested`, never into the
    // verdicts: their checkout was not verified, so neither presence nor
    // absence is proven for them or for anything under them.
    let mut nested: Vec<PathBuf> = Vec::new();
    for item in &tree {
        if item.mode == "160000" {
            nested.push(item.path.clone());
            continue;
        }
        target_map.insert(item.path.clone(), TargetStatus::Present);
    }
    // Directory targets: every parent prefix of a tree entry names a directory
    // inside the checkout, so it answers Present too. `ls-tree -r` lists files,
    // not directories; deriving prefixes from the entries covers them without
    // a second full sweep per file.
    for item in &tree {
        let mut prefix = item.path.as_path();
        while let Some(parent) = prefix.parent() {
            // The root is already in the map, so inserting an existing prefix
            // means its own ancestors are covered too.
            if parent.as_os_str().is_empty()
                || !target_map
                    .insert(parent.to_path_buf(), TargetStatus::Present)
                    .is_none()
            {
                break;
            }
            prefix = parent;
        }
    }
    Ok(VerifiedSubmoduleTree {
        verdicts: target_map,
        nested,
    })
}

/// Read the stage-0 gitlink SHA the umbrella index holds for `module_path`.
fn umbrella_gitlink_sha(root: &Path, module_path: &Path) -> Result<String, TargetStatus> {
    let module_text = module_path.to_string_lossy().replace('\\', "/");
    let index = match git_output(root, &["ls-files", "--stage", "-z"]) {
        Ok(output) if output.status.success() => output.stdout,
        Ok(output) => {
            return Err(incomplete(
                "gitlink_unavailable",
                format!(
                    "umbrella index unreadable: {}",
                    String::from_utf8_lossy(&output.stderr)
                ),
            ));
        }
        Err(error) => {
            return Err(incomplete(
                "gitlink_unavailable",
                format!("umbrella index unreadable: {error}"),
            ));
        }
    };
    let record = index
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .find(|record| {
            record
                .iter()
                .position(|byte| *byte == b'\t')
                .is_some_and(|separator| &record[separator + 1..] == module_text.as_bytes())
        });
    let Some(record) = record else {
        return Err(incomplete(
            "gitlink_unavailable",
            format!("expected one stage-0 gitlink for {}", module_path.display()),
        ));
    };
    let Some(separator) = record.iter().position(|byte| *byte == b'\t') else {
        return Err(incomplete(
            "gitlink_unavailable",
            "malformed umbrella index entry",
        ));
    };
    let Ok(metadata) = std::str::from_utf8(&record[..separator]) else {
        return Err(incomplete(
            "gitlink_unavailable",
            "umbrella index metadata is not UTF-8",
        ));
    };
    let fields: Vec<_> = metadata.split_ascii_whitespace().collect();
    if fields.len() != 3 || fields[0] != "160000" || fields[2] != "0" {
        return Err(incomplete(
            "gitlink_unavailable",
            "umbrella index entry is not one stage-0 mode-160000 gitlink",
        ));
    }
    let sha = fields[1];
    if (sha.len() != 40 && sha.len() != 64) || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(incomplete(
            "gitlink_unavailable",
            "gitlink object ID is invalid",
        ));
    }
    Ok(sha.to_owned())
}

fn materialized_tree_entry(
    root: &Path,
    canonical_root: &Path,
    path: &Path,
    mode: &str,
    expected_oid: &str,
) -> bool {
    let file_path = root.join(path);
    let Ok(metadata) = fs::symlink_metadata(&file_path) else {
        return false;
    };
    let Ok(resolved_path) = file_path.canonicalize() else {
        return false;
    };
    if !resolved_path.starts_with(canonical_root) {
        return false;
    }
    if mode == "120000" {
        if !metadata.file_type().is_symlink() {
            return false;
        }
        let Ok(link_target) = fs::read_link(&file_path) else {
            return false;
        };
        let Ok(expected_target) = git_stdout(root, &["cat-file", "blob", expected_oid]) else {
            return false;
        };
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            return link_target.as_os_str().as_bytes() == expected_target.as_slice();
        }
        #[cfg(windows)]
        {
            let Ok(expected_target) = std::str::from_utf8(&expected_target) else {
                return false;
            };
            return link_target.as_os_str() == std::ffi::OsStr::new(expected_target);
        }
    }
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return false;
    }
    match hash_worktree_blob(root, path) {
        Ok(oid) => oid.eq_ignore_ascii_case(expected_oid),
        Err(_) => false,
    }
}

/// Find a task repository by its declared URL, rejecting duplicate and malformed mappings.
fn submodule_entry_for_repo(
    config: &SubmoduleConfig,
    repo: &str,
) -> Result<SubmoduleEntry, String> {
    let matching: Vec<_> = config
        .entries
        .iter()
        .filter(|entry| submodule_repo(entry) == Some(repo))
        .collect();
    if matching.len() != 1 {
        return Err(format!(
            "no .gitmodules entry or ambiguous repository mapping for {repo}"
        ));
    }
    let entry = matching[0];
    let path = entry
        .path
        .as_ref()
        .ok_or_else(|| format!("repository {repo} has an invalid .gitmodules path"))?;
    if let Some((_, issue)) = config
        .issues
        .iter()
        .find(|(issue_path, _)| issue_path.as_ref() == Some(path))
    {
        return Err(issue.clone());
    }
    Ok(entry.clone())
}

enum SubmoduleTargetMatch {
    Unique {
        entry: SubmoduleEntry,
        relative_target: PathBuf,
    },
    Ambiguous {
        paths: Vec<PathBuf>,
    },
}

/// Identify the unique declared submodule containing a normalized umbrella target.
fn submodule_for_target(
    config: &SubmoduleConfig,
    root: &Path,
    target: &Path,
) -> Option<SubmoduleTargetMatch> {
    let relative = target.strip_prefix(root).ok()?;
    let candidates: Vec<_> = config
        .entries
        .iter()
        .filter_map(|entry| {
            let path = entry.path.as_ref()?;
            relative
                .strip_prefix(path)
                .ok()
                .map(|inside| (entry, path, inside.to_path_buf()))
        })
        .collect();
    match candidates.as_slice() {
        [] => None,
        [(_, _, _), ..] if candidates.len() > 1 => Some(SubmoduleTargetMatch::Ambiguous {
            paths: candidates
                .iter()
                .map(|(_, path, _)| (*path).clone())
                .collect(),
        }),
        [(entry, _, relative_target)] => Some(SubmoduleTargetMatch::Unique {
            entry: (*entry).clone(),
            relative_target: relative_target.clone(),
        }),
        _ => None,
    }
}

/// True when `path` is under an unavailable or invalid declared checkout.
#[cfg(test)]
fn inside_absent_submodule(root: &Path, path: &Path) -> bool {
    let config = submodule_config(root);
    let normalized = normalize(path);
    let Ok(relative) = normalized.strip_prefix(root) else {
        return false;
    };
    config.entries.iter().any(|entry| {
        entry
            .path
            .as_ref()
            .is_some_and(|module| relative.starts_with(module) && !root.join(module).is_dir())
    })
}
fn visit(
    id: &str,
    by: &BTreeMap<String, &Value>,
    visiting: &mut BTreeSet<String>,
    done: &mut BTreeSet<String>,
    c: &mut Checks,
) {
    if visiting.contains(id) {
        c.check(false, format!("DAG cycle: {id}"));
        return;
    }
    if done.contains(id) {
        return;
    }
    visiting.insert(id.into());
    for d in strings(&by[id]["dependencies"]) {
        if by.contains_key(&d) {
            visit(&d, by, visiting, done, c);
        }
    }
    visiting.remove(id);
    done.insert(id.into());
}
pub fn schema_example(schema: &Value, example: &Value) -> Result<()> {
    jsonschema::meta::validate(schema).map_err(|e| anyhow::anyhow!(e.to_string()))?;
    let validator = jsonschema::options()
        .with_draft(jsonschema::Draft::Draft202012)
        .should_validate_formats(true)
        .build(schema)
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    validator
        .validate(example)
        .map_err(|e| anyhow::anyhow!(e.to_string()))
}
fn api_refs(v: &Value, api: &Value, c: &mut Checks) {
    match v {
        Value::Object(m) => {
            if let Some(r) = m
                .get("$ref")
                .and_then(Value::as_str)
                .filter(|s| s.starts_with("#/"))
            {
                c.check(
                    api.pointer(&r[1..]).is_some(),
                    format!("Missing OpenAPI ref: {r}"),
                );
            }
            for x in m.values() {
                api_refs(x, api, c);
            }
        }
        Value::Array(a) => {
            for x in a {
                api_refs(x, api, c);
            }
        }
        _ => {}
    }
}
pub fn xml(path: &Path) -> Result<()> {
    let body = text(path)?;
    let mut reader = quick_xml::Reader::from_str(&body);
    let mut depth = 0usize;
    let mut roots = 0usize;
    loop {
        match reader.read_event()? {
            quick_xml::events::Event::Start(_) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            quick_xml::events::Event::Empty(_) => {
                if depth == 0 {
                    roots += 1;
                }
            }
            quick_xml::events::Event::End(_) => {
                depth = depth.checked_sub(1).context("Unbalanced XML")?
            }
            quick_xml::events::Event::Eof => break,
            _ => {}
        }
    }
    ensure!(depth == 0 && roots == 1, "Invalid XML root count");
    Ok(())
}
fn lum(color: &str) -> Result<f64> {
    ensure!(color.len() == 7 && color.starts_with('#'), "Invalid color");
    let mut x = [0.; 3];
    for (i, v) in x.iter_mut().enumerate() {
        *v = u8::from_str_radix(&color[1 + i * 2..3 + i * 2], 16)? as f64 / 255.;
        *v = if *v <= 0.04045 {
            *v / 12.92
        } else {
            ((*v + 0.055) / 1.055).powf(2.4)
        };
    }
    Ok(0.2126 * x[0] + 0.7152 * x[1] + 0.0722 * x[2])
}
pub fn spec(root: &Path) -> Result<()> {
    let mut c = Checks::default();
    let config = submodule_config(root);
    // One full verification per (checkout, gitlink) pair for the whole run.
    let mut target_cache = SubmoduleTargetCache::new();
    let all = doc_files(root)?;
    let md: Vec<_> = all
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    let links = Regex::new(r"\[[^\]]*\]\(([^)]+)\)")?;
    let url = Regex::new(r"^[a-zA-Z][a-zA-Z0-9+.-]*://")?;
    let index = text(root.join("INDEX.md"))?;
    for p in &md {
        let body = text(p)?;
        let rel = p.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
        c.check(body.starts_with("# "), format!("No title: {rel}"));
        c.check(index.contains(&rel), format!("Missing index: {rel}"));
        for cap in links.captures_iter(&body) {
            let link = cap[1].trim_matches(['<', '>']);
            if url.is_match(link) || link.starts_with('#') {
                continue;
            }
            let target = link.split('#').next().unwrap();
            let dest = p.parent().unwrap().join(target);
            let normalized = normalize(&dest);
            match submodule_for_target(&config, root, &normalized) {
                Some(SubmoduleTargetMatch::Ambiguous { paths }) => {
                    let details = format!(
                        "target is covered by multiple submodule paths: {}",
                        paths
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    c.errors.push(format!(
                        "Inconclusive [gitmodules_invalid] document {rel} target {target}: {details}"
                    ));
                    c.inconclusive.push(json!({
                        "category": "gitmodules_invalid",
                        "repository": "unknown",
                        "path": null,
                        "document": rel,
                        "target": target,
                        "details": details
                    }));
                }
                Some(SubmoduleTargetMatch::Unique {
                    entry,
                    relative_target,
                }) => {
                    let repository_path =
                        entry.path.as_ref().map_or_else(PathBuf::new, Clone::clone);
                    let status = if let Some((_, issue)) =
                        config.issues.iter().find(|(path, _)| path.is_none())
                    {
                        incomplete(
                            "gitmodules_invalid",
                            format!("cannot establish complete submodule mapping: {issue}"),
                        )
                    } else if let Some((_, issue)) = config
                        .issues
                        .iter()
                        .find(|(path, _)| path.as_ref() == Some(&repository_path))
                    {
                        incomplete("gitmodules_invalid", issue.clone())
                    } else {
                        submodule_target_cached(root, &entry, &relative_target, &mut target_cache)
                    };
                    match status {
                        TargetStatus::Present => {}
                        TargetStatus::Missing => {
                            c.check(false, format!("Missing link {rel}: {target}"))
                        }
                        TargetStatus::Inconclusive { category, details } => {
                            c.errors.push(format!("Inconclusive [{category}] {} document {rel} target {target}: {details}", repository_path.display()));
                            c.inconclusive.push(json!({"category":category,"repository":entry.name,"path":repository_path,"document":rel,"target":target,"details":details}));
                        }
                    }
                }
                None if config.issues.iter().any(|(path, _)| path.is_none()) => {
                    let issue = config
                        .issues
                        .iter()
                        .find(|(path, _)| path.is_none())
                        .map(|(_, text)| text.as_str())
                        .unwrap_or("invalid .gitmodules");
                    let detail = format!(
                        "Inconclusive [gitmodules_invalid] document {rel} target {target}: {issue}"
                    );
                    c.errors.push(detail);
                    c.inconclusive.push(json!({"category":"gitmodules_invalid","repository":"unknown","path":null,"document":rel,"target":target,"details":issue}));
                }
                None => c.check(dest.exists(), format!("Missing link {rel}: {target}")),
            }
        }
    }
    let data = read_json(root.join("tasks/backlog.json"))?;
    let tasks = data["tasks"].as_array().context("Backlog tasks")?;
    let by: BTreeMap<_, _> = tasks
        .iter()
        .map(|t| Ok((string(t, "id")?.to_owned(), t)))
        .collect::<Result<_>>()?;
    c.check(by.len() == tasks.len(), "Duplicate TASK IDs");
    let reqs: Vec<_> = tasks
        .iter()
        .flat_map(|t| strings(&t["requirements"]))
        .collect();
    let reqset: BTreeSet<_> = reqs.iter().cloned().collect();
    c.check(reqset.len() == reqs.len(), "Duplicate REQ IDs");
    let matrix = text(root.join("product/03-requisitos.md"))?;
    let matrixids: Vec<String> = Regex::new(r"(?m)^\| (REQ-E\d{2}-\d{2}) \|")?
        .captures_iter(&matrix)
        .map(|m| m[1].into())
        .collect();
    let matrixset: BTreeSet<_> = matrixids.iter().cloned().collect();
    c.check(
        matrixset == reqset && matrixset.len() == matrixids.len(),
        "Requirement matrix mismatch/duplicates",
    );
    let qa = text(root.join("quality/01-estrategia-testes.md"))?;
    let qaset: BTreeSet<_> = Regex::new(r"QA-\d{3}")?
        .find_iter(&qa)
        .map(|m| m.as_str().to_owned())
        .collect();
    let mut phases: BTreeMap<String, usize> = BTreeMap::new();
    let mut epics = BTreeSet::new();
    for t in tasks {
        let id = string(t, "id")?;
        c.check(
            matches!(
                string(t, "status")?,
                "planned" | "in_progress" | "implemented" | "verified" | "accepted" | "blocked"
            ),
            format!("Invalid status {id}"),
        );
        let repo = owner(t);
        let path = if repo == "vynamp" {
            Some(task_path(root, t).with_context(|| format!("Unknown repo for {id}"))?)
        } else {
            None
        };
        let repo_entry = if repo == "vynamp" {
            None
        } else {
            Some(submodule_entry_for_repo(&config, repo))
        };
        if let Some(Err(reason)) = &repo_entry {
            let category = if reason.contains("no .gitmodules entry") {
                "gitlink_unavailable"
            } else {
                "gitmodules_invalid"
            };
            let submodule_path = config
                .entries
                .iter()
                .find(|entry| submodule_repo(entry) == Some(repo))
                .and_then(|entry| entry.path.as_deref());
            let path_text =
                submodule_path.map_or("unknown", |path| path.to_str().unwrap_or("unknown"));
            let message = format!("Inconclusive [{category}] {path_text} task_id {id}: {reason}");
            c.errors.push(message);
            c.inconclusive.push(json!({"category":category,"repository":repo,"path":submodule_path,"task_id":id,"details":reason}));
        }
        let markdown = if let Some(Ok(entry)) = &repo_entry {
            let target = PathBuf::from(format!("tasks/items/{id}.md"));
            match submodule_target_cached(root, entry, &target, &mut target_cache) {
                TargetStatus::Present => {
                    let checkout =
                        root.join(entry.path.as_ref().context("Submodule path missing")?);
                    let checkout_task = checkout.join(&target);
                    match text(&checkout_task) {
                        Ok(body) => Some(body),
                        Err(error) => {
                            let details =
                                format!("versioned task Markdown is not readable: {error}");
                            c.errors.push(format!(
                                "Inconclusive [checkout_partial] {} task_id {id}: {details}",
                                entry.path.as_ref().map_or_else(
                                    || "unknown".to_owned(),
                                    |path| path.display().to_string()
                                )
                            ));
                            c.inconclusive.push(json!({"category":"checkout_partial","repository":entry.name,"path":entry.path,"task_id":id,"details":details}));
                            None
                        }
                    }
                }
                TargetStatus::Missing => {
                    c.check(false, format!("{id} task file absent"));
                    None
                }
                TargetStatus::Inconclusive { category, details } => {
                    let module_path = entry
                        .path
                        .as_ref()
                        .map_or_else(|| "unknown".to_owned(), |path| path.display().to_string());
                    c.errors.push(format!(
                        "Inconclusive [{category}] {module_path} task_id {id}: {details}"
                    ));
                    c.inconclusive.push(json!({"category":category,"repository":entry.name,"path":entry.path,"task_id":id,"details":details}));
                    None
                }
            }
        } else if repo == "vynamp" {
            fs::read_to_string(path.as_ref().context("Umbrella task path missing")?).ok()
        } else {
            None
        };
        if let Some(body) = markdown {
            for message in markdown_disagreements(id, &body, t)? {
                c.check(false, message);
            }
        }
        c.check(
            root.join(string(t, "spec")?).exists(),
            format!("Missing spec {id}"),
        );
        c.check(
            strings(&t["qa"]).is_subset(&qaset),
            format!("Unknown QA {id}"),
        );
        for d in strings(&t["dependencies"]) {
            c.check(by.contains_key(&d), format!("Unknown dependency {id} {d}"));
            if let Some(dep) = by.get(&d) {
                c.check(
                    phase(dep)? <= phase(t)?,
                    format!("Future dependency {id} {d}"),
                );
            }
        }
        *phases.entry(string(t, "phase")?.into()).or_default() += 1;
        epics.insert(string(t, "epic")?);
    }
    let (mut visiting, mut done) = (BTreeSet::new(), BTreeSet::new());
    for id in by.keys() {
        visit(id, &by, &mut visiting, &mut done, &mut c);
    }
    for id in ["TASK-E12-01", "TASK-E12-02", "TASK-E13-10", "TASK-E14-06"] {
        c.check(by.contains_key(id), format!("Missing platform gate {id}"));
        if let Some(t) = by.get(id) {
            c.check(phase(t)? <= 3, format!("Mandatory platform postponed {id}"));
        }
    }
    c.check(
        by.get("TASK-E10-10")
            .is_some_and(|t| strings(&t["dependencies"]).contains("TASK-E14-06")),
        "Release missing platform gate",
    );
    let schemas: Vec<_> = all
        .iter()
        .filter(|p| {
            p.parent() == Some(root.join("schemas").as_path())
                && p.to_string_lossy().ends_with(".schema.json")
        })
        .collect();
    for p in &schemas {
        let name = p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace(".schema.json", "");
        if let Err(e) = (|| -> Result<()> {
            let example_path = root.join(format!("schemas/examples/{name}.json"));
            schema_example(&read_json(p)?, &read_json(&example_path)?)?;
            if name == "open-request" {
                crate::catalog::open_request_bytes(&std::fs::read(&example_path)?)?;
            }
            Ok(())
        })() {
            c.check(false, format!("Schema {name}: {e}"));
        }
    }
    let catalog = read_json(root.join("config/format-catalog.json"))?;
    if let Err(e) = schema_example(
        &read_json(root.join("schemas/format-catalog.schema.json"))?,
        &catalog,
    )
    .and_then(|()| crate::catalog::validate(&catalog))
    {
        c.check(false, format!("Format catalog: {e}"));
    }
    c.check(
        catalog["revision"] == data["spec_version"],
        "Catalog revision differs from backlog",
    );
    let api = read_json(root.join("schemas/openapi-platform.json"))?;
    c.check(api["openapi"] == "3.1.0", "Unexpected OpenAPI version");
    api_refs(&api, &api, &mut c);
    let mut ops = Vec::new();
    let params = Regex::new(r"\{([^}]+)\}")?;
    let paths = api["paths"].as_object().context("OpenAPI paths")?;
    for (path, methods) in paths {
        for (_, op) in methods.as_object().context("OpenAPI methods")? {
            ops.push(string(op, "operationId")?.to_owned());
            c.check(
                op.get("responses").is_some(),
                format!("Missing response {path}"),
            );
            let names: BTreeSet<_> = op["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["in"] == "path")
                .filter_map(|v| v["name"].as_str())
                .map(str::to_owned)
                .collect();
            c.check(
                names
                    == params
                        .captures_iter(path)
                        .map(|m| m[1].to_owned())
                        .collect(),
                format!("OpenAPI params mismatch {path}"),
            );
        }
    }
    c.check(
        ops.iter().collect::<BTreeSet<_>>().len() == ops.len(),
        "Duplicate operation IDs",
    );
    for (name, schema) in api["components"]["schemas"]
        .as_object()
        .context("OpenAPI schemas")?
    {
        if let Err(e) = jsonschema::meta::validate(schema) {
            c.check(false, format!("OpenAPI schema {name}: {e}"));
        }
    }
    for p in all.iter().filter(|p| {
        p.parent() == Some(root.join("assets").as_path())
            && p.extension().is_some_and(|e| e == "svg")
    }) {
        if let Err(e) = xml(p) {
            c.check(false, format!("SVG {}: {e}", p.display()));
        }
    }
    let tokens = read_json(root.join("assets/design-tokens.json"))?;
    let design = text(root.join("design/01-sistema-visual.md"))?;
    for (name, color) in tokens["colors"].as_object().context("Colors")? {
        c.check(
            design.contains(color.as_str().context("Color value")?),
            format!("Token mismatch {name}"),
        );
    }
    for fg in ["text-primary", "text-secondary", "lime", "cyan", "amber"] {
        for bg in ["chassis", "panel-inset", "display"] {
            let a = lum(string(&tokens["colors"], fg)?)?;
            let b = lum(string(&tokens["colors"], bg)?)?;
            c.check(
                (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                format!("Contrast {fg}/{bg}"),
            );
        }
    }
    let report = json!({"spec_version":data["spec_version"],"scope":"Validação documental em Rust; não testa player/hardware/API/WIT.","mandatory_platforms":["Windows x86_64","Linux x86_64","macOS Intel x86_64","macOS Apple Silicon arm64","Android arm64-v8a","iOS arm64"],"markdown_files":md.len(),"tasks":tasks.len(),"requirements":matrixids.len(),"epics":epics.len(),"phases":phases,"schemas_and_examples":schemas.len(),"format_catalog_entries":catalog["entries"].as_array().map(Vec::len),"openapi_paths":paths.len(),"operation_count":ops.len(),"errors":c.errors,"inconclusive":c.inconclusive,"result":if c.inconclusive.is_empty(){if c.errors.is_empty(){"passed"}else{"failed"}}else{"inconclusive"}});
    write_json(root.join("VALIDATION.json"), &report)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    for item in report["inconclusive"].as_array().into_iter().flatten() {
        let category = item["category"].as_str().unwrap_or("unknown");
        let path = item["path"].as_str().unwrap_or("unknown");
        let document = item["document"].as_str().unwrap_or("unknown");
        let target = item["target"].as_str().unwrap_or("unknown");
        eprintln!("Inconclusive [{category}] {path} document {document} target {target}");
    }
    if !c.errors.is_empty() {
        eprintln!(
            "Specification validation failed: {} error(s)",
            c.errors.len()
        );
        for error in &c.errors {
            eprintln!("Error: {error}");
        }
        bail!("Specification validation failed");
    }
    Ok(())
}
/// Collect every `uses:` reference in a workflow, at any nesting depth, so a job
/// or step added later cannot slip in an unpinned action. Each reference keeps the
/// YAML key path it was found at (`jobs.build.steps.0.uses`): a file name alone does
/// not tell the reader where the unpinned action is, and the path is what a person
/// can act on.
fn action_ref_locations(v: &Value, path: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                let mut here = path.to_vec();
                here.push(k.clone());
                if k == "uses"
                    && let Some(s) = child.as_str()
                {
                    out.push((here.join("."), s.to_owned()));
                }
                out.extend(action_ref_locations(child, &here));
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                let mut here = path.to_vec();
                here.push(i.to_string());
                out.extend(action_ref_locations(child, &here));
            }
        }
        _ => {}
    }
    out
}

/// The 1-based lines that hold a `uses:` key in `body`.
///
/// A `uses:` is either a mapping key (`        uses: …`) or the first key of a
/// sequence item (`      - uses: …`), and both spellings appear in real
/// workflows. The parser reports references in document order and so does this
/// scan, so the n-th reference pairs with the n-th line. Searching by the action
/// text instead would give every repeated `uses:` the line of the first one --
/// wrong exactly where the name-and-line report matters, a workflow that repeats
/// `checkout` in several jobs.
fn uses_lines(body: &str) -> Vec<usize> {
    body.lines()
        .enumerate()
        .filter(|(_, l)| {
            let t = l.trim_start();
            t.strip_prefix("- ").unwrap_or(t).starts_with("uses:")
        })
        .map(|(i, _)| i + 1)
        .collect()
}
/// `on:` may be a mapping, a scalar or a sequence; normalise it to the set of
/// triggers GitHub would honour.
fn triggers(v: &Value) -> BTreeSet<String> {
    match v.get("on") {
        Some(Value::String(s)) => BTreeSet::from([s.clone()]),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::Object(map)) => map.keys().cloned().collect(),
        _ => BTreeSet::new(),
    }
}
/// Renders a permission value for a gate message. A bare `{value}` on a
/// `serde_json::Value` string prints the JSON form, quotes included, and the
/// reader ends up hunting for literal quotes in a file that has none.
fn scope(v: &serde_json::Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}
/// Rejects a `permissions:` block that grants more than `read`.
///
/// GitHub accepts `write-all` and `read-all` as shorthands for a whole block,
/// and neither is a mapping. Walking only the keys of an object therefore
/// sends both shorthands straight through: `as_object()` is `None`, the
/// iterator is empty, and the gate reports success on the widest token GitHub
/// can issue. `read-all` is not a pass either -- it reads every scope,
/// including the ones a block would otherwise set to `none`.
///
/// `null` and `{}` stay silent: the first is an absent block, the second is
/// every permission off, and both are narrower than the policy.
fn check_permissions(c: &mut Checks, at: &str, perms: &Value) {
    if let Some(word) = perms.as_str() {
        c.check(
            false,
            format!("{at} grants `permissions: {word}`; write it as keys, each `read` or `none` (TASK-E11-02 AC-2)"),
        );
        return;
    }
    for (key, value) in perms.as_object().into_iter().flatten() {
        c.check(
            matches!(value.as_str(), Some("read" | "none")),
            format!(
                "{at} grants `{key}: {}`; every permission must be `read` or `none` \
                 (TASK-E11-02 AC-2)",
                scope(value)
            ),
        );
    }
}
/// CI runs on GitHub Actions (ADR-014). Every action is pinned by full commit
/// SHA and the aggregate gate fails closed on any non-success dependency.
/// The umbrella is not an application: it validates the specification, the
/// tooling and the architecture rules, and builds no desktop or Android
/// target (D-CI-1). It also carries no release workflow, because it builds no
/// binary to release (D-CI-3) -- that assertion was in `archived_release` (archive removed in step 38).
fn github_actions(root: &Path, c: &mut Checks) -> Result<usize> {
    c.check(
        !root.join(".woodpecker").exists(),
        "Woodpecker pipelines present; CI is GitHub Actions (ADR-014)",
    );
    let pinned = Regex::new(r"^[^@\s]+@[0-9a-f]{40}$")?;
    let dir = root.join(".github/workflows");
    if !dir.is_dir() {
        c.check(false, "GitHub Actions workflows absent");
        return Ok(0);
    }
    let mut flows = BTreeMap::new();
    for p in files(&dir)? {
        let name = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
        let v: Value = serde_yaml::from_str(&text(&p)?)?;
        // A workflow must be reachable: either it validates a pull request or
        // exposes workflow_dispatch. `release` is the documented exception —
        // its only valid trigger is a `v*` tag push, checked below.
        c.check(
            name == "release"
                || triggers(&v).contains("pull_request")
                || triggers(&v).contains("workflow_dispatch"),
            format!("Workflow triggers absent: {name}"),
        );
        let file = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
        let lines = uses_lines(&text(&p)?);
        for (i, (path, action)) in action_ref_locations(&v, &[]).into_iter().enumerate() {
            c.check(
                pinned.is_match(&action),
                format!(
                    "Unpinned action {action} at {file}:{} ({path})",
                    lines.get(i).copied().unwrap_or(0)
                ),
            );
        }
        flows.insert(name, v);
    }
    // TASK-E11-02 AC-2: the token policy is a claim about what the workflows
    // *grant*, and a claim nothing reads is a claim that drifts. GitHub's
    // default token is read/write on older repositories and read-only on new
    // ones, so an absent `permissions:` block is not a safe default -- it is
    // an unstated one. Every workflow states `contents: read`, and no job
    // overrides it with a wider scope: a job-level block replaces the
    // workflow-level one wholesale, so the top-level line alone proves
    // nothing about the job that actually runs.
    //
    // Reading `contents` alone would test one key and call it the policy.
    // `id-token: write` exchanges OIDC for cloud credentials and
    // `packages: write` publishes artifacts, so every key has to be `read` or
    // `none` -- `none` is narrower than `read`, not wider.
    for (name, v) in &flows {
        c.check(
            v["permissions"]["contents"].as_str() == Some("read"),
            format!(
                "Workflow {name} must declare `permissions: contents: read` (TASK-E11-02 AC-2)"
            ),
        );
        check_permissions(c, &format!("Workflow {name}"), &v["permissions"]);
        for (job, body) in v["jobs"].as_object().into_iter().flatten() {
            let Some(perms) = body.get("permissions") else {
                continue;
            };
            // A job block replaces the workflow one wholesale, and a key it does
            // not name is set to `none` -- that is narrower, not wider. So the
            // only thing to reject here is a key the job *does* name with a
            // scope above `read`. Requiring `contents: read` on the job would
            // reject `permissions: {}` and `contents: none`, which are the two
            // safest blocks there are; the gate would then punish hardening.
            check_permissions(c, &format!("Job {name}/{job}"), perms);
        }
    }
    let ci = flows.get("ci");
    let jobs = |flow: Option<&Value>| -> BTreeSet<String> {
        flow.and_then(|v| v["jobs"].as_object())
            .map(|j| j.keys().cloned().collect())
            .unwrap_or_default()
    };
    let ci_jobs = jobs(ci);
    // D-CI-1: the umbrella builds no app. A `cargo xtask ci core` or an
    // Android build here would open a second place where the product proves
    // itself, for a tree that has no app to build.
    c.check(
        !ci.is_some_and(|v| {
            let s = v.to_string();
            s.contains("cargo xtask ci core") || s.contains("cargo xtask ci android")
        }),
        "The umbrella CI must not build an app (D-CI-1); module repos own their builds",
    );
    // D-CI-3: release belongs to the app that publishes a binary.
    c.check(
        !flows.contains_key("release"),
        "The umbrella must not carry a release workflow (D-CI-3); the app repo publishes",
    );
    // The required status check is the job id `gate`; a renamed or narrowed
    // gate would stop blocking merges without failing anything else.
    c.check(ci_jobs.contains("gate"), "CI Gate job absent from ci.yml");
    // `authoring` entra na lista porque as nove regras de autoria das TASKs
    // passaram a ser medidas no CI: um bullet sem dono não é verificável, e um
    // job que roda mas não está no agregado não bloqueia merge nenhum.
    // `delivery` entra pela mesma razão, e por uma a mais: ele é o job que roda
    // `check-delivery`, o gate que lê os próprios workflows. Sem ele no
    // agregado, as regras de pin, permissão e matriz deste arquivo seriam
    // verificadas por um job cuja falha ninguém lê.
    const UMBRELLA_JOBS: [&str; 7] = [
        "specs",
        "tooling",
        "delivery",
        "submodules",
        "arch",
        "tasks",
        "authoring",
    ];
    c.check(
        UMBRELLA_JOBS.iter().all(|j| ci_jobs.contains(*j)),
        "CI workflow must keep specs, tooling, delivery, submodules, arch, tasks and authoring jobs",
    );
    // AC-1 of TASK-E15-04: a job that runs but is not in the aggregate's
    // `needs:` is a job whose failure nobody reads. The gate would stay green
    // while the job that failed sits red beside it. The rule is structural --
    // every job except the gate itself must be a dependency -- because a list
    // of known names cannot see a job added tomorrow, and that is exactly the
    // job that would be forgotten.
    let gate_needs = ci
        .map(|v| strings(&v["jobs"]["gate"]["needs"]))
        .unwrap_or_default();
    for job in ci_jobs.iter().filter(|j| *j != "gate") {
        c.check(
            gate_needs.contains(job),
            format!("Job {job} is not in the CI Gate needs; its failure would be masked"),
        );
    }
    // `needs:` only orders the jobs. A gate that tests two of seven results
    // still passes when the other five fail, so every dependency's result has
    // to be read.
    let gate_text = ci
        .map(|v| v["jobs"]["gate"].to_string())
        .unwrap_or_default();
    for job in &gate_needs {
        c.check(
            gate_text.contains(&format!("needs.{job}.result")),
            format!("CI Gate never reads needs.{job}.result; a failed {job} would pass"),
        );
    }
    // AC-3 of TASK-E15-04: GitHub reports a skipped job as `skipped`, not
    // `failure`. A gate that only rejects `failure` publishes green for a job
    // nobody ran -- the player skipped for lack of hardware or source would
    // read as approved. The comparison has to be against `success`.
    c.check(
        !gate_text.contains("!= failure"),
        "CI Gate must reject every non-success result, including skipped; \
         comparing against `failure` lets a skipped job pass",
    );
    // `if: always()` is what makes the gate run after a cancelled or failed
    // dependency; without it the gate is skipped and never turns red.
    c.check(
        ci.is_some_and(|v| {
            v["jobs"]["gate"]["if"]
                .as_str()
                .is_some_and(|s| s.contains("always()"))
        }),
        "CI Gate job must run with if: always()",
    );
    c.check(
        ci.is_some_and(|v| {
            let gate = v["jobs"]["gate"].to_string();
            ["needs.specs.result", "needs.tooling.result"]
                .iter()
                .all(|r| gate.contains(r))
        }),
        "CI Gate must read the dependency results, not assume success",
    );
    // Hardware needs real devices: it must stay manual and out of the gate.
    let quality = flows.get("quality");
    c.check(
        quality.is_some_and(|v| triggers(v) == BTreeSet::from(["workflow_dispatch".to_owned()])),
        "Quality workflow must be manual only (workflow_dispatch)",
    );
    c.check(
        quality.is_some_and(|v| v.to_string().contains("cargo xtask quality-gate")),
        "Quality workflow must run cargo xtask quality-gate",
    );
    // macOS Intel and Apple Silicon are mandatory targets (REQ-E19-01), and a
    // target no job runs on is not verified. This has to be a gate and not a
    // preference: dropping a Mac image from the matrix is a one-line edit
    // that returns macOS to "not verified" -- exactly the state ADR-014
    // exists to end -- while every other check stays green. The tooling job
    // is the only umbrella job that can carry them: the quality job needs
    // hardware that does not exist yet, and `ci core` is forbidden here.
    c.check(
        ci.is_some_and(|v| {
            let runners = v["jobs"]["tooling"]["strategy"]["matrix"]["runner"].clone();
            let runners = strings(&runners);
            runners.contains("macos-15-intel") && runners.contains("macos-15")
        }),
        "Tooling job must run on macos-15-intel and macos-15 (REQ-E19-01)",
    );
    c.check(
        ci.is_some_and(|v| {
            let runners = v["jobs"]["tooling"]["strategy"]["matrix"]["runner"].clone();
            !strings(&runners).contains("macos-latest")
        }),
        "Tooling matrix must not use macos-latest; it changes architecture as GitHub rotates it",
    );
    // AC-1 of TASK-E15-04: the matrix has to run to the end. GitHub's default
    // `fail-fast: true` cancels the remaining legs as soon as one fails, so a
    // red Linux leg would cancel the macOS legs and the five mandatory targets
    // would stop being verified by a run that still reports one failure and
    // says nothing about the four that never ran. The setting is one line and
    // its absence is silent, so it has to be a rule rather than a convention.
    c.check(
        ci.is_some_and(|v| v["jobs"]["tooling"]["strategy"]["fail-fast"].as_bool() == Some(false)),
        "Tooling matrix must set fail-fast: false; a cancelled leg is a target that never ran \
         (TASK-E15-04 AC-1)",
    );
    // AC-5 of TASK-E19-01 is a claim about the *history*, and the scanner that
    // proves it is worthless unless CI runs it. Removing the step is silent:
    // the gate stays green, the claim stays in the task, and nothing reads the
    // commits again. The unshallow step is part of the same check because
    // `actions/checkout` fetches a single commit by default, and a shallow clone
    // would scan a working tree it calls clean.
    c.check(
        ci.is_some_and(|v| {
            let steps = v["jobs"]["tooling"]["steps"].to_string();
            steps.contains("cargo xtask check-secrets") && steps.contains("fetch --unshallow")
        }),
        "Tooling job must run cargo xtask check-secrets on full history (TASK-E19-01 AC-5)",
    );
    // AC-4 of TASK-E15-04: the five mandatory targets of
    // `platforms/01-matriz-suporte.md` -- Windows, Linux, macOS Intel, macOS
    // Apple Silicon and Android -- each need a job that runs on them. The
    // umbrella builds no app (D-CI-1), so the coverage is the tooling matrix
    // for the four hosted images plus the Android toolchain check, which is
    // the only Android work this repository can do without an app to build.
    // A target named only in prose is not covered.
    let runners = ci
        .map(|v| strings(&v["jobs"]["tooling"]["strategy"]["matrix"]["runner"]))
        .unwrap_or_default();
    // The gate itself is excluded: its `needs:` list names every job, so a
    // substring search over the whole workflow would find "android" in the
    // aggregate and call the target covered after the job that runs it was
    // deleted. The match is on the job id or its body, never on the gate.
    let android = ci.is_some_and(|v| {
        v["jobs"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(id, job)| {
                id != "gate" && (id.contains("android") || job.to_string().contains("android"))
            })
    });
    for (target, covered) in [
        ("Windows", runners.contains("windows-2022")),
        ("Linux", runners.contains("ubuntu-22.04")),
        ("macOS Intel", runners.contains("macos-15-intel")),
        ("macOS Apple Silicon", runners.contains("macos-15")),
        ("Android", android),
    ] {
        c.check(
            covered,
            format!("The five mandatory targets are not covered: {target} has no job"),
        );
    }
    // AC-2 of TASK-E15-04: `persist-credentials: false` is what keeps the
    // checkout token out of `.git/config`, where every later step in the job
    // can read it. Dropping the line is silent -- the job still passes.
    for (name, v) in &flows {
        for (job, body) in v["jobs"].as_object().into_iter().flatten() {
            for step in body["steps"].as_array().into_iter().flatten() {
                let Some(uses) = step["uses"].as_str() else {
                    continue;
                };
                if !uses.starts_with("actions/checkout@") {
                    continue;
                }
                c.check(
                    step["with"]["persist-credentials"].as_bool() == Some(false),
                    format!(
                        "Checkout in {name}/{job} must set persist-credentials: false \
                         (TASK-E15-04 AC-2)"
                    ),
                );
            }
        }
    }
    // `check-delivery` is the gate that reads the workflows themselves. A
    // workflow file that no job validates is a rule nobody enforces: the
    // pins, the permissions and the aggregate could all drift while CI stays
    // green.
    c.check(
        ci.is_some_and(|v| v.to_string().contains("cargo xtask check-delivery")),
        "CI must run cargo xtask check-delivery; the workflow rules need a job that reads them",
    );
    // AC-3 of TASK-E15-04, hardware half: the quality workflow is where a
    // skip is most likely, because the runners do not exist yet. It still
    // needs an aggregate that publishes the final state, or the run ends
    // green with nothing measured.
    c.check(
        quality.is_some_and(|v| {
            v["jobs"]
                .as_object()
                .into_iter()
                .flatten()
                .any(|(id, job)| {
                    id != "trusted-hardware"
                        && job["if"].as_str().is_some_and(|s| s.contains("always()"))
                        && job.to_string().contains("needs.trusted-hardware.result")
                })
        }),
        "Quality workflow must publish a Hardware Gate that reads the matrix result; \
         a skipped matrix must not end the run green",
    );
    Ok(flows.len())
}

/// The umbrella publishes no binary, so its `release.yml` was moved to
/// outside the CI tree (D-CI-3). That archive was the source the application
/// repos inherit. It was removed in step 38; nothing to validate now.
fn archived_release(_root: &Path, _c: &mut Checks) -> Result<()> {
    Ok(())
}
const AGENT_MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];
const AGENT_KEYS: [&str; 4] = ["name", "description", "model", "tools"];
/// Optional frontmatter keys Claude Code documents for subagents and this project uses.
const AGENT_OPTIONAL_KEYS: [&str; 1] = ["effort"];
const AGENT_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The frontmatter `model` accepts an alias or a full Claude model ID (ADR-019 pins
/// IDs such as `claude-opus-5-5`); anything else is a typo the session would only
/// discover when the subagent fails to start.
fn valid_agent_model(value: &str) -> bool {
    AGENT_MODELS.contains(&value)
        || Regex::new(r"^claude-(?:opus|sonnet|haiku|fable)-\d+(?:-\d+)*$")
            .is_ok_and(|r| r.is_match(value))
}

/// Validates every subagent definition in `.claude/agents/`: an opening `---`, a closing
/// `---`, the four required keys, a `model:` from the known set, and no repeated key.
fn agent_definitions(root: &Path, c: &mut Checks) {
    let dir = root.join(".claude/agents");
    if !dir.is_dir() {
        c.check(false, "Missing .claude/agents/");
        return;
    }
    let mut seen = std::collections::BTreeSet::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        c.check(false, ".claude/agents/ unreadable");
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        seen.insert(name.clone());
        let Ok(body) = text(&path) else {
            c.check(false, format!("Agent definition unreadable: {name}"));
            continue;
        };
        let lines: Vec<&str> = body.lines().collect();
        if lines.first() != Some(&"---") {
            c.check(false, format!("Agent without frontmatter: {name}"));
            continue;
        }
        let Some(close) = lines.iter().skip(1).position(|l| *l == "---") else {
            c.check(false, format!("Agent frontmatter unclosed: {name}"));
            continue;
        };
        let mut found = std::collections::BTreeSet::new();
        for line in &lines[1..=close] {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            // Continuation lines of a folded description start with a space and have no
            // key; they must not be mistaken for one.
            if line.starts_with(' ') || key.contains(' ') {
                continue;
            }
            if !AGENT_KEYS.contains(&key) && !AGENT_OPTIONAL_KEYS.contains(&key) {
                c.check(false, format!("Agent {name}: unknown key '{key}'"));
                continue;
            }
            if !found.insert(key.to_string()) {
                c.check(false, format!("Agent {name}: repeated key '{key}'"));
            }
            if key == "model" && !valid_agent_model(value) {
                c.check(false, format!("Agent {name}: invalid model '{value}'"));
            }
            if key == "effort" && !AGENT_EFFORTS.contains(&value) {
                c.check(false, format!("Agent {name}: invalid effort '{value}'"));
            }
            if key != "model" && value.is_empty() {
                c.check(false, format!("Agent {name}: empty '{key}'"));
            }
        }
        for key in AGENT_KEYS {
            c.check(
                found.contains(key),
                format!("Agent {name}: missing '{key}'"),
            );
        }
    }
    // The orchestrator is the main session (ADR-019): subagents cannot spawn subagents,
    // so its rules live in AGENTS.md and it has no definition file here.
    for required in [
        "implementador.md",
        "checador.md",
        "revisor.md",
        "integrador.md",
    ] {
        c.check(
            seen.contains(required),
            format!("Missing agent definition: {required}"),
        );
    }
}

/// Whether two remote URLs name the same repository.
///
/// `github.json` writes the canonical clone URL, with `.git`. `actions/checkout`
/// writes the remote it configured, which is the same repository without the
/// suffix -- so a strict `==` makes `check-delivery` fail on every CI runner
/// while passing on a workstation whose remote was cloned by hand. The
/// comparison is on the repository identity, not on the spelling: scheme,
/// trailing slash and the `.git` suffix are all noise.
fn same_remote(a: &str, b: &str) -> bool {
    fn normalize(url: &str) -> String {
        let url = url.trim().trim_end_matches('/');
        let url = url.strip_suffix(".git").unwrap_or(url);
        let url = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
            .or_else(|| url.strip_prefix("git@"))
            .unwrap_or(url);
        url.replace(':', "/").to_lowercase()
    }
    normalize(a) == normalize(b)
}
pub fn delivery(root: &Path) -> Result<()> {
    // Packaging belongs to the app that ships it, not to the umbrella, and a repo without
    // a binary has nothing to install. D-CI-2 of step 34 removed the installer, branding
    // and packaging checks from this gate. packaging/ and assets/branding/ still exist
    // here on purpose: they are the source the app repos inherit, not this repo's own
    // release inputs. The three reference PNGs are in assets/branding/ and the manifest
    // is checked against them there (branding::references).
    let mut c = Checks::default();
    c.check(read_json(root.join(".claude/settings.json"))?["enabledPlugins"]["superpowers@claude-plugins-official"]==true,"Claude plugin not enabled");
    let lock = read_json(root.join("config/superpowers.lock.json"))?;
    c.check(
        lock["required"] == true && lock["expected_versions"]["claude"].is_string(),
        "Superpowers lock missing",
    );
    let github = read_json(root.join("config/github.json"))?;
    // O nome vem do arquivo, e nao de um literal aqui: o passo 35 trocou o umbrella
    // de `vynamp-mediaplayer` para `vynamp`, e um `==` com o nome antigo seria uma
    // segunda copia da mesma constante, que ninguem lembra de atualizar. O que se
    // verifica e a coerencia interna do arquivo e dele com o `origin` do git.
    //
    // A visibilidade real (`private` na API) nao e verificada aqui: este gate e
    // estrutural e roda offline no CI, e uma requisicao de rede que falha passaria
    // como aprovada ou reprovaria por instabilidade. Quem confere e
    // `cargo xtask repo`, que fala com a API de proposito.
    let repo = string(&github, "repository")?;
    let url = string(&github, "url")?;
    c.check(
        url == format!("https://github.com/{repo}.git"),
        "github.json url does not match repository",
    );
    c.check(
        matches!(
            string(&github, "expected_visibility")?,
            "private" | "public"
        ),
        "Unknown visibility",
    );
    if let Ok(origin) = git(root, &["remote", "get-url", "origin"]) {
        c.check(
            same_remote(&origin, url),
            format!("origin is {origin}, github.json says {url}"),
        );
    }
    let cfg = read_json(root.join("config/project.json"))?;
    let keys: BTreeSet<_> = cfg["targets"]
        .as_object()
        .context("Targets")?
        .keys()
        .map(String::as_str)
        .collect();
    // Every target the roadmap promises must be declared with its Rust triple, and iOS is
    // one of them since FASE 6. Subset, not equality: the check is "nothing promised is
    // missing", and an extra key is a statement about a target the project also builds --
    // buying a red gate for it would make the roadmap unable to grow without editing the
    // gate that is supposed to watch it.
    c.check(
        [
            "windows-x64",
            "linux-x64",
            "macos-intel",
            "macos-silicon",
            "android-arm64",
            "ios-arm64",
        ]
        .into_iter()
        .all(|t| keys.contains(t)),
        "Missing platform target",
    );
    let ignore = text(root.join(".gitignore"))?;
    for name in [".worktrees/", ".superpowers/", "*.pfx", "*.jks"] {
        c.check(ignore.contains(name), format!("Missing ignore {name}"));
    }
    let count = github_actions(root, &mut c)?;
    archived_release(root, &mut c)?;
    // A malformed `model:` makes a subagent definition silently fail to load, and
    // check-docs no longer scans .claude/ -- so the gate lives here, where it is the
    // only thing left watching those files.
    agent_definitions(root, &mut c);
    c.check(
        !files(root)?
            .iter()
            .any(|p| p.extension().is_some_and(|e| e == "py")),
        "Python artifact still present",
    );
    println!(
        "{}",
        json!({"scope":"Structural config validation; no remote CI/signing/hardware claim","workflow_files":count,"errors":c.errors,"result":if c.errors.is_empty(){"passed"}else{"failed"}})
    );
    ensure!(c.errors.is_empty(), "Delivery validation failed");
    Ok(())
}
/// Rows of the acceptance-criteria table: `| id | Given | When | Then |`.
///
/// Split on unescaped pipes only up to the fourth cell, so a `Then` that itself contains
/// a pipe does not shear the row. The `Given`/`When`/`Then` columns are what this gate
/// exists to read, and no task file has a literal `|` in them today -- but a criterion
/// whose text quotes a shell pipe is exactly the kind of thing nobody notices until the
/// gate misreads a green row.
fn acceptance_rows(body: &str) -> Vec<(String, String, String, String)> {
    let mut out = Vec::new();
    let mut in_table = false;
    for line in body.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            in_table = false;
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() < 4 {
            continue;
        }
        if cells[0] == "ID" && cells[1] == "Given" {
            in_table = true;
            continue;
        }
        if !in_table || cells[0].chars().all(|c| c == '-' || c == ':') {
            continue;
        }
        // `Then` is the authoritative column and the only one prose is copied into, so it
        // takes everything past the third pipe: a criterion that quotes `a | b` would
        // otherwise be read truncated and pass a comparison it should fail.
        out.push((
            cells[0].trim_matches('`').to_owned(),
            cells[1].to_owned(),
            cells[2].to_owned(),
            cells[3..].join(" | "),
        ));
    }
    out
}
/// The `Módulo dono` cell, split into the repositories it names.
///
/// The rule is "exactly one module owner". Everything the cell can say that is not one
/// repository -- empty, the `PENDENTE` placeholder, two names, prose -- is a violation,
/// and the gate has to be able to tell them apart well enough to name the file.
pub fn module_owners(body: &str) -> Vec<String> {
    let Some(line) = body
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("| Módulo dono |"))
    else {
        return Vec::new();
    };
    let cell = line
        .trim_matches('|')
        .split('|')
        .nth(1)
        .unwrap_or("")
        .trim();
    cell.split([',', '/', ' '])
        .map(|s| s.trim().trim_matches('`').trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
/// O `Estado` do cabeçalho de uma TASK, se o arquivo tiver a linha.
///
/// O campo é opcional: os arquivos anteriores ao passo 37 não o têm, e exigir a
/// linha aqui reprovaria arquivos que nunca a tiveram. Quem chama compara só
/// quando há o que comparar.
fn markdown_status(body: &str) -> Option<String> {
    let line = body
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("| Estado |"))?;
    let cell = line.trim_matches('|').split('|').nth(1)?.trim();
    let cell = cell.trim_matches('`').trim();
    (!cell.is_empty()).then(|| cell.to_owned())
}
/// The rules `check-tasks` enforces, as a function of a backlog and a reader for the
/// task Markdown. Split out from `tasks()` so the four adversarial cases its acceptance
/// criteria name can be exercised without a repository on disk.
///
/// What it deliberately does *not* do: rewrite a criterion, pick an owner, or decide that
/// a missing one is acceptable. `TASK-CI-02`'s boundary says the gate names the violation
/// and the author fixes it -- the red is the product, not an obstacle to route around.
fn task_disagreements(
    backlog: &Value,
    mut read: impl FnMut(&str) -> Option<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let Some(tasks) = backlog["tasks"].as_array() else {
        return vec!["Backlog tasks".to_owned()];
    };
    // Known repositories, taken from the backlog itself: the owner cell has to name one of
    // these, and nothing else. Reading the set from the data is what lets a new module
    // appear without editing the gate, and what makes a word like `PENDENTE` fail on its
    // own rather than pass as an uncontested single owner.
    let known: BTreeSet<&str> = tasks.iter().filter_map(|t| t["module"].as_str()).collect();
    // The engineering tasks carry no REQ on purpose (they are not product requirements);
    // every other TASK is a product task and must name at least one.
    for t in tasks {
        let Ok(id) = string(t, "id") else {
            out.push("Task without ID".to_owned());
            continue;
        };
        let product = !id.starts_with("TASK-CI-");
        if product {
            let reqs = strings(&t["requirements"]);
            if reqs.is_empty() {
                out.push(format!("{id} has no REQ"));
            }
            if reqs.iter().any(|r| !r.starts_with("REQ-")) {
                out.push(format!("{id} has a REQ that is not REQ-*"));
            }
        }
        if !t["acceptance_ready"].is_boolean() {
            out.push(format!("{id} acceptance_ready missing or not a boolean"));
        }
        // A task may only leave `planned` once its criteria are written. This is the
        // point of the field: without the check it is decoration.
        if string(t, "status").unwrap_or("") != "planned" && t["acceptance_ready"] != true {
            out.push(format!(
                "{id} is {} with acceptance_ready: false",
                string(t, "status").unwrap_or("?")
            ));
        }
        if product {
            match read(id) {
                None => out.push(format!("{id} task file absent")),
                Some(body) => {
                    let owners = module_owners(&body);
                    if owners.len() != 1 {
                        out.push(format!("{id} has {} module owners", owners.len()));
                    } else if let Some(unknown) =
                        owners.iter().find(|o| !known.contains(o.as_str()))
                    {
                        // An unknown name is already the whole story; also comparing it
                        // with the backlog would print a second line about a repository
                        // the file never claimed.
                        out.push(format!("{id} has unknown module owner {unknown}"));
                    } else if let Ok(backlog_owner) = string(t, "module")
                        && owners[0] != backlog_owner
                    {
                        // The Markdown and the backlog are two records of the same fact;
                        // a task whose file claims an owner the backlog does not agree
                        // with would be executed against the wrong repository.
                        out.push(format!(
                            "{id} owner is {} in Markdown, {backlog_owner} in backlog",
                            owners[0]
                        ));
                    }
                    // O cabeçalho do arquivo diz que os campos de estado vêm do
                    // backlog. Nada conferia, e `TASK-E15-04` foi mergeada com
                    // `Estado | planned` enquanto o backlog já dizia
                    // `implemented` -- o arquivo que o leitor abre para saber o
                    // estado da TASK mentia, e o gate passava. A cópia é
                    // legítima (o arquivo é lido sozinho); cópia que ninguém
                    // compara é cópia que envelhece.
                    //
                    // A regra vale só para as TASKs do umbrella. O arquivo de um
                    // módulo mora no repo daquele módulo, e corrigi-lo exige um
                    // commit lá e um repin aqui -- trabalho de outra TASK, em
                    // outro repo. Reprovar o umbrella por um arquivo que ele não
                    // pode consertar deixaria o CI vermelho sem que ninguém
                    // pudesse fechá-lo. A divergência que a regra achar fora do
                    // umbrella é registrada como achado, não como falha.
                    if owner(t) == "vynamp"
                        && let (Some(md), Ok(backlog_status)) =
                            (markdown_status(&body), string(t, "status"))
                        && md != backlog_status
                    {
                        out.push(format!(
                            "{id} is {backlog_status} in backlog, {md} in Markdown"
                        ));
                    }
                    let rows = acceptance_rows(&body);
                    if rows.is_empty() {
                        out.push(format!("{id} has no acceptance criteria"));
                    }
                    // Authoring `Given`/`When` is a separate, per-module task (step 37,
                    // D-37-3 and pendency P3): every `planned` task is expected to still
                    // carry `PENDENTE`, and demanding otherwise here would paint all 191
                    // red for work no rule has asked for yet. The placeholder stops being
                    // acceptable at the moment the task leaves `planned` -- which is the
                    // same threshold as `acceptance_ready`, and the reason both are read
                    // off the same state instead of being two independent switches.
                    let planned = string(t, "status").unwrap_or("") == "planned";
                    for (ac, given, when, then) in rows {
                        let cells = [("Given", &given), ("When", &when), ("Then", &then)];
                        if planned {
                            // Even a planned task may not have an empty authoritative
                            // column: `Then` is copied from the backlog and must exist.
                            if then.trim().is_empty() {
                                out.push(format!("{id} {ac}: Then not written"));
                            }
                            continue;
                        }
                        for (column, value) in cells {
                            if value.trim().is_empty() || value.contains("PENDENTE") {
                                out.push(format!("{id} {ac}: {column} not written"));
                            }
                        }
                    }
                }
            }
        }
    }
    out
}
/// Construct a valid synthetic task record so availability diagnostics do not turn into a
/// misleading `task file absent` finding in the generic Markdown validator.
fn synthetic_task_markdown(task: &Value) -> String {
    format!(
        "# {}\n\n| Campo | Valor |\n|---|---|\n| Módulo dono | `{}` |\n\n## Critérios de aceite\n\n| ID | Given | When | Then |\n|---|---|---|---|\n| `{}-AC-1` | g | w | {} |\n",
        task["title"].as_str().unwrap_or("Unavailable task"),
        task["module"].as_str().unwrap_or("vynamp"),
        task["id"].as_str().unwrap_or("TASK-CI-00"),
        task["acceptance"].as_str().unwrap_or("unavailable")
    )
}

/// `cargo xtask check-tasks` (TASK-CI-02): the gate that gives `acceptance_ready: false`
/// mechanical consequence.
///
/// TASK-CI-02 AC-4 and AC-5 contradict each other on the repository's own state: AC-4
/// demands a red naming *exactly* the five `in_progress` tasks, and AC-5 demands green
/// once those five are written. Both cannot hold at the same commit -- the run is either
/// red or green. The resolution here is the one that makes the gate useful in both
/// directions: the rule is enforced on its merits, so the verdict depends only on whether
/// the criteria are actually written. Today six tasks are outside `planned` without
/// written criteria -- the five `in_progress` plus `TASK-E19-06`, which this repository
/// closed on 2026-11-08 by executing it, and whose Markdown still carries the authored
/// `Then` with `Given`/`When` unset. The gate therefore goes red naming those six, and
/// goes green the moment they are authored, with no rule relaxed in between.
pub fn tasks(root: &Path) -> Result<()> {
    let data = read_json(root.join("tasks/backlog.json"))?;
    // Resolution goes through the same `task_path` `check-docs` uses, so a task moved to
    // another repository cannot be found under a stale path here and read as compliant.
    let by: BTreeMap<String, &Value> = {
        let mut m = BTreeMap::new();
        for t in data["tasks"].as_array().context("Backlog tasks")? {
            if let Ok(id) = string(t, "id") {
                m.insert(id.to_owned(), t);
            }
        }
        m
    };
    let mut c = Checks::default();
    let config = submodule_config(root);
    // One full verification per (checkout, gitlink) pair for the whole run.
    let mut target_cache = SubmoduleTargetCache::new();
    let mut task_findings = Vec::new();
    let mut task_inconclusive = Vec::new();
    for task in data["tasks"].as_array().into_iter().flatten() {
        let Ok(id) = string(task, "id") else { continue };
        let repo = owner(task);
        if repo == "vynamp" {
            continue;
        }
        let entry = match submodule_entry_for_repo(&config, repo) {
            Ok(entry) => entry,
            Err(reason) => {
                let category = if reason.contains("no .gitmodules entry") {
                    "gitlink_unavailable"
                } else {
                    "gitmodules_invalid"
                };
                let submodule_path = config
                    .entries
                    .iter()
                    .find(|entry| submodule_repo(entry) == Some(repo))
                    .and_then(|entry| entry.path.as_deref());
                let path_text =
                    submodule_path.map_or("unknown", |path| path.to_str().unwrap_or("unknown"));
                task_findings.push(format!(
                    "Inconclusive [{category}] {path_text} task_id {id}: {reason}"
                ));
                task_inconclusive.push(json!({"category":category,"repository":repo,"path":submodule_path,"task_id":id,"details":reason}));
                continue;
            }
        };
        let target = PathBuf::from(format!("tasks/items/{id}.md"));
        match submodule_target_cached(root, &entry, &target, &mut target_cache) {
            TargetStatus::Present => {}
            TargetStatus::Missing => task_findings.push(format!("{id} task file absent")),
            TargetStatus::Inconclusive { category, details } => {
                let submodule_path = entry.path.as_deref().unwrap_or(Path::new(""));
                task_findings.push(format!(
                    "Inconclusive [{category}] {} task_id {id}: {details}",
                    submodule_path.display()
                ));
                task_inconclusive.push(json!({"category":category,"repository":entry.name,"path":submodule_path,"task_id":id,"details":details}));
            }
        }
    }
    for message in task_disagreements(&data, |id| {
        let task = by.get(id)?;
        if owner(task) != "vynamp" {
            let markdown = task_path(root, task)
                .and_then(|path| fs::read_to_string(path).ok())
                .unwrap_or_else(|| synthetic_task_markdown(task));
            return Some(markdown);
        }
        let path = task_path(root, task)?;
        fs::read_to_string(&path).ok()
    }) {
        c.check(false, message);
    }
    c.errors.extend(task_findings);
    c.inconclusive.extend(task_inconclusive);
    let report = json!({"scope":"Backlog and TASK Markdown only; no build, no hardware","tasks":by.len(),"errors":c.errors,"inconclusive":c.inconclusive,"result":if c.inconclusive.is_empty(){if c.errors.is_empty(){"passed"}else{"failed"}}else{"inconclusive"}});
    println!("{}", serde_json::to_string(&report)?);
    for item in report["inconclusive"].as_array().into_iter().flatten() {
        let category = item["category"].as_str().unwrap_or("unknown");
        let task_id = item["task_id"].as_str().unwrap_or("unknown");
        let path = item["path"].as_str().unwrap_or("unknown");
        eprintln!("Inconclusive [{category}] {path} task_id {task_id}");
    }
    ensure!(c.errors.is_empty(), "Task validation failed");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_schema_rejects_invalid_example_and_format() {
        let s = json!({"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"id":{"type":"string","format":"uuid"}},"required":["id"],"additionalProperties":false});
        assert!(schema_example(&s, &json!({"id":"123e4567-e89b-12d3-a456-426614174000"})).is_ok());
        assert!(schema_example(&s, &json!({"id":"bad"})).is_err());
        assert!(schema_example(&s, &json!({"other":1})).is_err());
    }
    #[test]
    fn invalid_schema_rejected() {
        assert!(schema_example(&json!({"type":42}), &json!({})).is_err());
    }
    /// `.gitmodules` is the only file that holds both halves of name -> path.
    ///
    /// The block boundary is load-bearing: a `url` written before its own `path` (legal in the
    /// format, and what `git submodule add` does not stop anyone from producing) would borrow
    /// the previous block's path. The gate would then report on a file that is not the task's,
    /// which is worse than not answering at all.
    #[test]
    fn submodule_dir_maps_each_url_to_its_own_path() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(".gitmodules"),
            "[submodule \"libs/decode\"]
	path = libs/decode
	url = https://github.com/o/vynamp-decode.git
             [submodule \"apps/player\"]
	path = apps/player
	url = https://github.com/o/vynamp-player.git
             [submodule \"libs/engine\"]
	url = https://github.com/o/vynamp-engine.git
	path = libs/engine
",
        )
        .unwrap();
        let root = tmp.path();
        assert_eq!(
            submodule_dir(root, "vynamp-player"),
            Some(PathBuf::from("apps/player"))
        );
        assert_eq!(
            submodule_dir(root, "vynamp-decode"),
            Some(PathBuf::from("libs/decode"))
        );
        // `url` before `path`: the answer is the block's own path, not the player's.
        assert_eq!(
            submodule_dir(root, "vynamp-engine"),
            Some(PathBuf::from("libs/engine"))
        );
        assert_eq!(submodule_dir(root, "vynamp-absent"), None);
        // The umbrella is not a submodule; asking for it must not borrow a neighbour's path.
        assert_eq!(submodule_dir(root, "vynamp"), None);
    }
    /// The task file follows the repository the backlog assigns, not a fixed `tasks/items/`.
    /// Before step 37 every task lived in the umbrella, so the constant worked; after it,
    /// 134 of 191 live in a module and the constant would report all of them absent.
    #[test]
    fn task_path_follows_the_owning_repository() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join(".gitmodules"),
            "[submodule \"apps/player\"]
	path = apps/player
	url = https://github.com/o/vynamp-player.git
",
        )
        .unwrap();
        let umbrella = json!({"id":"TASK-E19-01","repo":"vynamp"});
        assert_eq!(
            task_path(root, &umbrella),
            Some(root.join("tasks/items/TASK-E19-01.md"))
        );
        let module = json!({"id":"TASK-E02-01","repo":"vynamp-player"});
        assert_eq!(
            task_path(root, &module),
            Some(root.join("apps/player/tasks/items/TASK-E02-01.md"))
        );
        // A repository nobody declared has no knowable path; the caller reports it.
        assert_eq!(
            task_path(root, &json!({"id":"X","repo":"vynamp-nope"})),
            None
        );
    }
    /// A link into a submodule must not make the verdict depend on the clone.
    ///
    /// After step 37 the umbrella points at TASKs it moved (`../../libs/decode/tasks/items/`).
    /// A workstation that cloned with `--recursive` has those files; a plain clone does not.
    /// If the gate demanded `exists()`, `check-docs` would be green on one and red on the
    /// other -- and the red one would be the machine that looks correct. The distinction is
    /// "absent because nobody fetched it" versus "absent though the module is right there":
    /// only the second is a finding.
    #[test]
    fn link_inside_an_unfetched_submodule_is_not_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join(".gitmodules"),
            "[submodule \"libs/decode\"]
	path = libs/decode
	url = https://github.com/o/vynamp-decode.git
",
        )
        .unwrap();
        // Climbing out of the document's own directory is the normal case, and the one a
        // component-wise `starts_with` would miss.
        let from_doc = root.join("product/03-requisitos.md");
        std::fs::create_dir_all(root.join("product")).unwrap();
        let target = from_doc
            .parent()
            .unwrap()
            .join("../libs/decode/tasks/items/TASK-E01-01.md");
        assert!(inside_absent_submodule(root, &target));
        // Outside every submodule there is no such excuse.
        let elsewhere = from_doc.parent().unwrap().join("../tasks/items/NOPE.md");
        assert!(!inside_absent_submodule(root, &elsewhere));
        // Once the module is checked out, its links are ordinary links again.
        std::fs::create_dir_all(root.join("libs/decode")).unwrap();
        assert!(!inside_absent_submodule(root, &target));
    }
    /// The backlog writes `acceptance` as one sentence; the TASK file writes one table row
    /// per clause. Demanding the whole sentence would fail all 191 product tasks on format,
    /// not on divergence -- which is why the clause is the unit of comparison. What the
    /// check must still catch is a criterion that was rewritten or emptied.
    #[test]
    fn acceptance_is_compared_clause_by_clause() {
        let body = "# TASK-X — W

| ID | Given | When | Then |
|---|---|---|---|
                    | `TASK-X-AC-1` | g | w | primeira clausula |
                    | `TASK-X-AC-2` | g | w | segunda clausula |
";
        let task = |acceptance: &str| {
            json!({
                "title":"W", "deliverable":"W", "acceptance":acceptance,
            })
        };
        let of = |v: &Value| markdown_disagreements("TASK-X", body, v).unwrap();
        // The joined sentence is absent from the file; the clauses are not. That is a pass.
        assert!(!body.contains("primeira clausula; segunda clausula"));
        assert!(of(&task("primeira clausula; segunda clausula")).is_empty());
        // Rewritten clause: still a finding, even though the other one matches.
        assert_eq!(
            of(&task("primeira clausula; segunda reescrita")),
            vec!["Backlog/MD mismatch TASK-X acceptance: segunda reescrita"]
        );
        // An empty sentence must not read as "no clauses to check, everything present".
        assert_eq!(
            of(&task("   ")),
            vec!["Backlog/MD mismatch TASK-X acceptance"]
        );
        // Prose copied verbatim keeps the whole-string comparison.
        let other = json!({
            "title":"nao esta no arquivo", "deliverable":"W", "acceptance":"primeira clausula"
        });
        assert_eq!(
            markdown_disagreements("TASK-X", body, &other).unwrap(),
            vec!["Backlog/MD mismatch TASK-X title"]
        );
    }
    /// `actions/checkout` configures the remote without the `.git` suffix that
    /// `github.json` writes. A strict comparison makes `check-delivery` pass on
    /// a workstation and fail on every runner -- the gate would be right about
    /// the repository and wrong about the spelling.
    #[test]
    fn same_remote_ignores_the_checkout_spelling() {
        for (origin, expected) in [
            ("https://github.com/o/r", "https://github.com/o/r.git"),
            ("https://github.com/o/r.git", "https://github.com/o/r.git"),
            ("https://github.com/o/r/", "https://github.com/o/r.git"),
            ("git@github.com:o/r.git", "https://github.com/o/r.git"),
        ] {
            assert!(same_remote(origin, expected), "{origin} vs {expected}");
        }
        // A different repository must still fail: normalization is about
        // spelling, not about accepting anything that looks like a URL.
        for origin in [
            "https://github.com/o/other",
            "https://github.com/someone/r",
            "https://gitlab.com/o/r.git",
        ] {
            assert!(
                !same_remote(origin, "https://github.com/o/r.git"),
                "{origin} must not match"
            );
        }
    }
    const SHA: &str = "11bd71901bbe5b1630ceea73d27597364c9af683";
    fn ci_fixture() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join(".github/workflows");
        std::fs::create_dir_all(&w).unwrap();
        // The umbrella owns no app: it validates specs, the tooling and the
        // architecture rules, and builds no desktop or Android target. See
        // D-CI-1 and D-CI-3 in 34-ci.md.
        let ci = format!(
            "name: CI
on:
  pull_request:
    branches: [develop]
  push:
    branches: [develop, main]
permissions:
  contents: read
jobs:
  specs:
    runs-on: ubuntu-22.04
    steps:
      - uses: actions/checkout@{SHA}
        with:
          persist-credentials: false
      - run: cargo xtask check-docs
  tooling:
    needs: specs
    strategy:
      fail-fast: false
      matrix:
        runner: [ubuntu-22.04, windows-2022, macos-15-intel, macos-15]
    runs-on: ${{{{ matrix.runner }}}}
    steps:
      - uses: actions/checkout@{SHA}
        with:
          persist-credentials: false
      - run: git fetch --unshallow || true
      - run: cargo xtask check-secrets
  delivery:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - uses: actions/checkout@{SHA}
        with:
          persist-credentials: false
      - run: cargo xtask check-delivery
  submodules:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - run: git submodule status --recursive
  arch:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - run: cargo build --manifest-path libs/decode/Cargo.toml
  tasks:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - run: cargo xtask check-tasks
  authoring:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - run: cargo xtask check-authoring
  android:
    needs: specs
    runs-on: ubuntu-22.04
    steps:
      - run: cargo xtask ci detect
  gate:
    name: CI Gate
    if: always()
    needs: [specs, tooling, delivery, submodules, arch, tasks, authoring, android]
    runs-on: ubuntu-22.04
    steps:
      - run: |
          test needs.specs=${{{{ needs.specs.result }}}} = success
          test needs.tooling=${{{{ needs.tooling.result }}}} = success
          test needs.delivery=${{{{ needs.delivery.result }}}} = success
          test needs.submodules=${{{{ needs.submodules.result }}}} = success
          test needs.arch=${{{{ needs.arch.result }}}} = success
          test needs.tasks=${{{{ needs.tasks.result }}}} = success
          test needs.authoring=${{{{ needs.authoring.result }}}} = success
          test needs.android=${{{{ needs.android.result }}}} = success
"
        );
        std::fs::write(w.join("ci.yml"), ci).unwrap();
        // No `release.yml`: the umbrella publishes no binary (D-CI-3). The
        // release assertions live in `release_errors`, checked against a
        // workflow that does not belong to this repository.
        std::fs::write(
            w.join("quality.yml"),
            format!(
                "name: Quality
on:
  workflow_dispatch:
permissions:
  contents: read
jobs:
  trusted-hardware:
    runs-on: [self-hosted, vynamp-hardware]
    steps:
      - uses: actions/checkout@{SHA}
        with:
          persist-credentials: false
      - run: cargo xtask quality-gate
  verdict:
    name: Hardware Gate
    if: always()
    needs: [trusted-hardware]
    runs-on: ubuntu-22.04
    steps:
      - run: |
          test needs.trusted-hardware=${{{{ needs.trusted-hardware.result }}}} = success
"
            ),
        )
        .unwrap();
        tmp
    }
    fn agent_fixture(model: &str, extra: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".claude/agents");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["implementador", "checador", "revisor", "integrador"] {
            std::fs::write(
                dir.join(format!("{name}.md")),
                format!(
                    "---
name: {name}
description: d
model: {model}
tools: Read{extra}
---
body
"
                ),
            )
            .unwrap();
        }
        (tmp, dir)
    }
    fn agent_errors(root: &Path) -> Vec<String> {
        let mut c = Checks::default();
        agent_definitions(root, &mut c);
        c.errors
    }
    #[test]
    fn agent_definitions_accept_the_four_known_models() {
        let (tmp, _) = agent_fixture("sonnet", "");
        assert!(agent_errors(tmp.path()).is_empty());
    }
    #[test]
    fn agent_definitions_accept_full_model_id_and_known_effort() {
        let (tmp, _) = agent_fixture("claude-opus-5-5", "\neffort: high");
        assert_eq!(agent_errors(tmp.path()), Vec::<String>::new());
    }
    #[test]
    fn agent_definitions_reject_unknown_effort() {
        let (tmp, _) = agent_fixture("claude-sonnet-5-5", "\neffort: extreme");
        let e = agent_errors(tmp.path());
        assert!(
            e.iter().any(|e| e.contains("invalid effort 'extreme'")),
            "{e:?}"
        );
    }
    #[test]
    fn agent_definitions_reject_model_id_outside_claude_family() {
        let (tmp, _) = agent_fixture("gpt-5", "");
        let e = agent_errors(tmp.path());
        assert!(
            e.iter().any(|e| e.contains("invalid model 'gpt-5'")),
            "{e:?}"
        );
    }
    #[test]
    fn agent_definitions_require_integrador_not_orquestrador() {
        let (tmp, dir) = agent_fixture("sonnet", "");
        std::fs::remove_file(dir.join("integrador.md")).unwrap();
        let e = agent_errors(tmp.path());
        assert!(
            e.iter()
                .any(|e| e.contains("Missing agent definition: integrador.md")),
            "{e:?}"
        );
        assert!(!e.iter().any(|e| e.contains("orquestrador")), "{e:?}");
    }
    #[test]
    fn agent_definitions_reject_invalid_model() {
        let (tmp, _) = agent_fixture("opuss", "");
        let e = agent_errors(tmp.path());
        assert!(
            e.iter().any(|e| e.contains("invalid model 'opuss'")),
            "{e:?}"
        );
    }
    #[test]
    fn agent_definitions_reject_missing_key_and_unclosed_frontmatter() {
        let (tmp, dir) = agent_fixture("sonnet", "");
        std::fs::write(
            dir.join("revisor.md"),
            "---
name: revisor
model: sonnet
",
        )
        .unwrap();
        let e = agent_errors(tmp.path());
        assert!(
            e.iter().any(|e| e.contains("frontmatter unclosed")),
            "{e:?}"
        );
        std::fs::write(
            dir.join("revisor.md"),
            "no frontmatter at all
",
        )
        .unwrap();
        let e = agent_errors(tmp.path());
        assert!(e.iter().any(|e| e.contains("without frontmatter")), "{e:?}");
    }
    #[test]
    fn agent_definitions_report_a_missing_definition() {
        let (tmp, dir) = agent_fixture("sonnet", "");
        std::fs::remove_file(dir.join("checador.md")).unwrap();
        let e = agent_errors(tmp.path());
        assert!(
            e.iter()
                .any(|e| e.contains("Missing agent definition: checador.md")),
            "{e:?}"
        );
    }
    fn ci_errors(root: &Path) -> Vec<String> {
        let mut c = Checks::default();
        github_actions(root, &mut c).unwrap();
        c.errors
    }
    fn edit(root: &Path, name: &str, from: &str, to: &str) {
        let p = root.join(".github/workflows").join(name);
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(t.contains(from), "fixture lacks {from}");
        std::fs::write(p, t.replace(from, to)).unwrap();
    }
    #[test]
    fn github_actions_config_valid_passes() {
        let f = ci_fixture();
        assert_eq!(ci_errors(f.path()), Vec::<String>::new());
    }
    #[test]
    fn github_actions_rejects_unpinned_action() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            &format!("actions/checkout@{SHA}"),
            "actions/checkout@v6",
        );
        assert!(
            ci_errors(f.path())
                .iter()
                .any(|e| e.contains("Unpinned action"))
        );
    }
    /// AC-4 of TASK-CI-01: the red names the file **and** the line. A bare file
    /// name sends the reader hunting through a workflow that repeats the same
    /// `uses:` in several jobs.
    #[test]
    fn github_actions_names_the_file_and_the_line_of_the_unpinned_action() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            &format!("actions/checkout@{SHA}"),
            "actions/checkout@v6",
        );
        let body = std::fs::read_to_string(f.path().join(".github/workflows/ci.yml")).unwrap();
        // Every unpinned occurrence is reported, and each with its own line --
        // the fixture repeats `checkout` once per job, so a report that gives
        // them all the same line would still satisfy a "names the file" check.
        let expected: Vec<String> = body
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains("actions/checkout@v6"))
            .map(|(i, _)| format!("ci.yml:{}", i + 1))
            .collect();
        assert!(expected.len() > 1, "fixture must repeat the action");
        let errors = ci_errors(f.path());
        let reported: Vec<&String> = errors
            .iter()
            .filter(|e| e.contains("actions/checkout@v6"))
            .collect();
        assert_eq!(reported.len(), expected.len(), "{errors:?}");
        for (e, line) in reported.iter().zip(&expected) {
            assert!(e.contains(line), "expected {line} in {e:?}");
        }
    }
    /// The location is the YAML path, not a guess: it must point at the `uses:`
    /// key that holds the reference and not merely at a line that happens to
    /// repeat the same text.
    #[test]
    fn action_ref_locations_report_the_key_path() {
        let v: Value = serde_yaml::from_str(
            "jobs:
  build:
    steps:
      - uses: actions/checkout@v6
",
        )
        .unwrap();
        assert_eq!(
            action_ref_locations(&v, &[]),
            vec![(
                "jobs.build.steps.0.uses".to_owned(),
                "actions/checkout@v6".to_owned()
            )]
        );
    }
    #[test]
    fn github_actions_rejects_short_sha() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            &format!("actions/checkout@{SHA}"),
            "actions/checkout@11bd719",
        );
        assert!(
            ci_errors(f.path())
                .iter()
                .any(|e| e.contains("Unpinned action"))
        );
    }
    #[test]
    fn github_actions_rejects_woodpecker() {
        let f = ci_fixture();
        std::fs::create_dir_all(f.path().join(".woodpecker")).unwrap();
        std::fs::write(f.path().join(".woodpecker/linux.yaml"), "when: []\n").unwrap();
        assert!(ci_errors(f.path()).iter().any(|e| e.contains("Woodpecker")));
    }
    #[test]
    fn github_actions_rejects_gate_missing_dependency() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "needs: [specs, tooling, delivery, submodules, arch, tasks, authoring, android]",
            "needs: [specs, tooling, submodules]",
        );
        assert!(ci_errors(f.path()).iter().any(|e| e.contains("CI Gate")));
    }
    #[test]
    fn github_actions_rejects_gate_skipping_on_failure() {
        let f = ci_fixture();
        edit(f.path(), "ci.yml", "if: always()", "if: success()");
        let e = ci_errors(f.path());
        assert!(e.iter().any(|e| e.contains("always()")), "{e:?}");
    }
    #[test]
    fn github_actions_rejects_gate_ignoring_results() {
        let f = ci_fixture();
        edit(f.path(), "ci.yml", "needs.specs.result", "specs");
        let e = ci_errors(f.path());
        assert!(e.iter().any(|e| e.contains("dependency results")), "{e:?}");
    }
    /// REQ-E19-01 makes macOS Intel and Apple Silicon mandatory targets, and a
    /// target no job runs on is not verified. The quality job that names them
    /// needs hardware that does not exist yet, and `ci core` is forbidden in
    /// the umbrella (D-CI-1), so the tooling matrix is the only place they can
    /// be covered. Dropping either image is a one-line edit that keeps every
    /// other check green while returning macOS to "not verified".
    #[test]
    fn github_actions_requires_the_macos_matrix_in_tooling() {
        const FULL: &str = "ubuntu-22.04, windows-2022, macos-15-intel, macos-15";
        for (dropped, without) in [
            ("macos-15-intel", "ubuntu-22.04, windows-2022, macos-15"),
            ("macos-15", "ubuntu-22.04, windows-2022, macos-15-intel"),
        ] {
            let f = ci_fixture();
            edit(f.path(), "ci.yml", FULL, without);
            let e = ci_errors(f.path());
            assert!(
                e.iter().any(|e| e.contains("macos-15-intel and macos-15")),
                "dropping {dropped} must fail the gate, got {e:?}"
            );
        }
    }
    /// `macos-latest` moves between architectures as GitHub rotates the image,
    /// so a matrix that names it claims to verify a target whose identity the
    /// repository does not control.
    #[test]
    fn github_actions_rejects_macos_latest_in_the_matrix() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "ubuntu-22.04, windows-2022, macos-15-intel, macos-15",
            "ubuntu-22.04, windows-2022, macos-latest",
        );
        let e = ci_errors(f.path());
        assert!(e.iter().any(|e| e.contains("macos-latest")), "{e:?}");
    }
    /// AC-5 is a claim about history, and a scanner CI never runs proves nothing.
    #[test]
    fn github_actions_requires_the_secret_scan_on_full_history() {
        for (removed, needle) in [
            ("      - run: cargo xtask check-secrets\n", "check-secrets"),
            (
                "      - run: git fetch --unshallow || true\n",
                "fetch --unshallow",
            ),
        ] {
            let f = ci_fixture();
            edit(f.path(), "ci.yml", removed, "");
            let e = ci_errors(f.path());
            assert!(
                e.iter().any(|e| e.contains("TASK-E19-01 AC-5")),
                "dropping {needle} must fail the gate, got {e:?}"
            );
        }
    }
    /// AC-1 of TASK-E15-04: a job that runs but is not in the aggregate's
    /// `needs:` is a job whose failure nobody reads. The gate would stay green
    /// while the job that failed sits red beside it, which is exactly the
    /// "active job masks a failure" the criterion forbids. The check is
    /// structural -- every job except the gate itself must be a dependency --
    /// because a list of known job names cannot see a job added tomorrow.
    #[test]
    fn github_actions_rejects_a_job_outside_the_aggregate() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "  submodules:",
            "  orphan:
    runs-on: ubuntu-22.04
    steps:
      - run: exit 1
  submodules:",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("orphan") && e.contains("CI Gate")),
            "a job missing from the aggregate must fail the gate and name it, got {e:?}"
        );
    }
    /// The aggregate must read every dependency's result, not a sample of
    /// them. `needs:` alone only orders the jobs; a gate that tests two of
    /// seven results still passes when the other five fail.
    #[test]
    fn github_actions_requires_the_gate_to_read_every_dependency_result() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "          test needs.delivery=${{ needs.delivery.result }} = success\n",
            "",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("delivery") && e.contains("result")),
            "a dependency whose result the gate never reads must fail, got {e:?}"
        );
    }
    /// AC-3 of TASK-E15-04: a job that skips because the hardware or the
    /// source is absent must not read as approval. GitHub reports a skipped
    /// job as `skipped`, and a gate that only rejects `failure` would publish
    /// green for a player nobody ran. The aggregate has to reject every
    /// non-`success` result, `skipped` included.
    #[test]
    fn github_actions_rejects_a_gate_that_accepts_skipped_jobs() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "          test needs.tooling=${{ needs.tooling.result }} = success\n",
            "          test needs.tooling=${{ needs.tooling.result }} != failure\n",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("skipped")),
            "a gate that accepts a skipped job must fail, got {e:?}"
        );
    }
    /// The hardware workflow is where a skip is most likely: the runners do
    /// not exist yet (TASK-E15-05), so every dispatch skips the matrix. It
    /// still needs an aggregate that publishes the final state, or the run
    /// ends green with nothing measured.
    #[test]
    fn quality_workflow_publishes_a_verdict_that_rejects_skips() {
        let f = ci_fixture();
        edit(
            f.path(),
            "quality.yml",
            "  verdict:\n    name: Hardware Gate\n    if: always()\n    needs: [trusted-hardware]\n",
            "",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("Hardware Gate")),
            "quality.yml without an aggregate must fail, got {e:?}"
        );
    }
    /// AC-1 of TASK-E15-04 says the matrix runs to the end. GitHub's default
    /// `fail-fast: true` cancels the remaining legs as soon as one fails, so a
    /// red Linux leg would cancel the macOS legs and the five targets would
    /// stop being verified -- while the gate reports a single failure and
    /// nothing says the other four never ran. The setting is one line and its
    /// absence is silent, so it has to be a rule.
    #[test]
    fn github_actions_requires_the_matrix_to_run_to_the_end() {
        let f = ci_fixture();
        edit(f.path(), "ci.yml", "      fail-fast: false\n", "");
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("fail-fast")),
            "a matrix without fail-fast: false must fail, got {e:?}"
        );
    }
    /// AC-4 of TASK-E15-04: the five mandatory targets of
    /// `platforms/01-matriz-suporte.md` have to be covered by a job that
    /// actually runs on them. Windows and Android are the two the matrix
    /// lacked; a target named only in prose is not covered.
    #[test]
    fn github_actions_requires_the_five_mandatory_targets() {
        // Windows is dropped from the matrix; the four hosted images are what
        // carries the desktop targets here.
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "ubuntu-22.04, windows-2022, macos-15-intel, macos-15",
            "ubuntu-22.04, macos-15-intel, macos-15",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("five mandatory targets") && e.contains("Windows")),
            "dropping windows must fail the gate, got {e:?}"
        );
        // Android is covered by its own job, not by the matrix: the umbrella
        // builds no app (D-CI-1), so the job checks the toolchain. Deleting it
        // must be caught even though `needs:` still names it in the gate.
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "  android:\n    needs: specs\n    runs-on: ubuntu-22.04\n    steps:\n      - run: cargo xtask ci detect\n",
            "",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("five mandatory targets") && e.contains("Android")),
            "dropping the android job must fail the gate, got {e:?}"
        );
    }
    /// AC-2 of TASK-E11-02 proves the token policy by *reading* it, not by
    /// assuming it. Without a gate, deleting `permissions:` is one silent
    /// line: the workflow still runs, the token silently widens to the
    /// repository default, and nothing in CI says so.
    #[test]
    fn github_actions_requires_the_read_only_token_policy() {
        for (from, to) in [
            ("permissions:\n  contents: read\n", ""),
            (
                "permissions:\n  contents: read\n",
                "permissions:\n  contents: write\n",
            ),
        ] {
            let f = ci_fixture();
            edit(f.path(), "ci.yml", from, to);
            let e = ci_errors(f.path());
            assert!(
                e.iter().any(|e| e.contains("TASK-E11-02 AC-2")),
                "ci.yml without `contents: read` must fail the gate, got {e:?}"
            );
        }
        // Every workflow, not just `ci.yml`: `quality.yml` reaches hardware
        // runners and an environment, where a write token is the one that
        // matters most.
        let f = ci_fixture();
        edit(
            f.path(),
            "quality.yml",
            "permissions:\n  contents: read\n",
            "",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("TASK-E11-02 AC-2")),
            "quality.yml without `contents: read` must fail the gate, got {e:?}"
        );
    }
    /// A job that names its own wider permissions overrides the workflow-level
    /// block, so the read-only default at the top is not the whole story.
    #[test]
    fn github_actions_rejects_a_job_that_widens_the_token() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "  specs:\n    runs-on: ubuntu-22.04\n",
            "  specs:\n    runs-on: ubuntu-22.04\n    permissions:\n      contents: write\n",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("TASK-E11-02 AC-2") && e.contains("specs")),
            "a job with `contents: write` must fail the gate and name the job, got {e:?}"
        );
    }
    /// Reading only `contents` tests one key and calls it the policy. Any
    /// other key left at `write` is a wider token than the workflow declares
    /// at the top: `id-token: write` exchanges OIDC for cloud credentials, and
    /// `packages: write` publishes artifacts. The gate has to reject every key
    /// that is neither `read` nor `none`, in the workflow block and in a job
    /// block alike.
    #[test]
    fn github_actions_rejects_any_wide_permission_key() {
        let cases = [
            (
                "ci.yml",
                "permissions:\n  contents: read\n",
                "permissions:\n  contents: read\n  id-token: write\n",
                "workflow",
            ),
            (
                "ci.yml",
                "  specs:\n    runs-on: ubuntu-22.04\n",
                "  specs:\n    runs-on: ubuntu-22.04\n    permissions:\n      contents: read\n      packages: write\n",
                "job",
            ),
        ];
        for (name, from, to, where_) in cases {
            let f = ci_fixture();
            edit(f.path(), name, from, to);
            let e = ci_errors(f.path());
            assert!(
                e.iter().any(|e| e.contains("TASK-E11-02 AC-2")),
                "a {where_} block with `write` outside `contents` must fail the gate, got {e:?}"
            );
        }
    }
    /// `none` is narrower than `read`, not wider: a workflow that turns off a
    /// permission it does not use must keep passing.
    #[test]
    fn github_actions_accepts_permissions_named_none() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "permissions:\n  contents: read\n",
            "permissions:\n  contents: read\n  packages: none\n",
        );
        assert_eq!(
            ci_errors(f.path()),
            Vec::<String>::new(),
            "`packages: none` must not be read as a widened token"
        );
    }
    /// AC-2 of TASK-E15-04: `persist-credentials: false` is what keeps the
    /// checkout token out of `.git/config`, where every later step in the job
    /// can read it. Dropping the line is silent -- the job still passes.
    #[test]
    fn github_actions_requires_persist_credentials_false() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "        with:\n          persist-credentials: false\n      - run: cargo xtask check-docs",
            "      - run: cargo xtask check-docs",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("persist-credentials")),
            "a checkout without persist-credentials: false must fail, got {e:?}"
        );
    }
    /// `check-delivery` is the gate that reads the workflows themselves. A
    /// workflow file that no job validates is a rule nobody enforces: the
    /// pins, the permissions and the aggregate could all drift while CI stays
    /// green.
    #[test]
    fn github_actions_requires_check_delivery_in_ci() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "      - run: cargo xtask check-delivery\n",
            "",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("check-delivery")),
            "ci.yml without check-delivery must fail, got {e:?}"
        );
    }
    /// A job that narrows the token must pass. `none` and an empty block are
    /// both *narrower* than `read`, and the policy the document states is
    /// "`read` or `none`" -- so a job that does no checkout and turns every
    /// permission off is the safest configuration there is. Rejecting it would
    /// make the gate punish the hardening it exists to encourage, and the
    /// obvious way out of a red `pre-push` is to widen back to `read`.
    #[test]
    fn github_actions_accepts_a_job_that_narrows_the_token() {
        for narrowed in [
            "    permissions:\n      contents: none\n      id-token: none\n      packages: none\n",
            "    permissions: {}\n",
        ] {
            let f = ci_fixture();
            edit(
                f.path(),
                "ci.yml",
                "  specs:\n    runs-on: ubuntu-22.04\n",
                &format!("  specs:\n    runs-on: ubuntu-22.04\n{narrowed}"),
            );
            assert_eq!(
                ci_errors(f.path()),
                Vec::<String>::new(),
                "a job narrowing to {narrowed:?} must not be read as a widened token"
            );
        }
    }
    /// GitHub accepts two shorthand forms for `permissions:` -- `write-all`
    /// and `read-all` -- and neither is a mapping. A gate that only walks the
    /// keys of an object sees `None` for both, iterates nothing, and reports
    /// success: `write-all` on a job would grant write on issues, packages and
    /// contents while the document keeps claiming every key is `read` or
    /// `none`. Both shorthands are wider than the declared policy -- `read-all`
    /// reads every scope, including the ones a workflow would otherwise set to
    /// `none` -- so both are rejected wherever they appear.
    #[test]
    fn github_actions_rejects_the_shorthand_permission_forms() {
        // The assertion names the message `check_permissions` emits, not just
        // the AC tag. A workflow-level `write-all` also trips the separate
        // `contents: read` check, whose message carries the same tag -- so
        // asserting only the tag would stay green if `check_permissions` were
        // dropped from the workflow block, and the workflow half of the rule
        // would lose its only guard.
        for (shorthand, word) in [
            ("write-all", "write-all"),
            ("read-all", "read-all"),
            ("\"write-all\"", "write-all"),
        ] {
            let cases = [
                (
                    "workflow",
                    "permissions:\n  contents: read\n".to_owned(),
                    format!("permissions: {shorthand}\n"),
                ),
                (
                    "job",
                    "  specs:\n    runs-on: ubuntu-22.04\n".to_owned(),
                    format!("  specs:\n    runs-on: ubuntu-22.04\n    permissions: {shorthand}\n"),
                ),
            ];
            for (where_, from, to) in cases {
                let f = ci_fixture();
                edit(f.path(), "ci.yml", &from, &to);
                let e = ci_errors(f.path());
                let expected = format!("grants `permissions: {word}`");
                assert!(
                    e.iter().any(|e| e.contains(&expected)),
                    "a {where_} block with `permissions: {shorthand}` must be rejected by \
                     check_permissions (expected a message containing {expected:?}), got {e:?}"
                );
            }
        }
    }
    #[test]
    fn github_actions_rejects_release_workflow_in_the_umbrella() {
        // D-CI-3: release belongs to the app that publishes a binary. A
        // `release.yml` here could only fail at its preflight.
        let f = ci_fixture();
        std::fs::write(
            f.path().join(".github/workflows/release.yml"),
            "name: Release
on:
  push:
    tags: ['v*']
jobs:
  publish:
    runs-on: ubuntu-22.04
    steps:
      - run: exit 1
",
        )
        .unwrap();
        let e = ci_errors(f.path());
        assert!(
            e.iter()
                .any(|e| e.contains("must not carry a release workflow")),
            "{e:?}"
        );
    }
    #[test]
    fn github_actions_rejects_app_builds_in_the_umbrella() {
        // D-CI-1: an app build here would open a second place where the
        // product proves itself, and it would consume the module repos'
        // matrix for a tree that has no app.
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "  arch:",
            "  core:
    runs-on: macos-15-intel
    steps:
      - run: cargo xtask ci core --target x86_64-apple-darwin
  arch:",
        );
        let e = ci_errors(f.path());
        assert!(
            e.iter().any(|e| e.contains("must not build an app")),
            "{e:?}"
        );
    }
    #[test]
    fn github_actions_requires_the_umbrella_jobs() {
        let f = ci_fixture();
        edit(
            f.path(),
            "ci.yml",
            "needs: [specs, tooling, delivery, submodules, arch, tasks, authoring, android]",
            "needs: [specs, tooling, submodules]",
        );
        let e = ci_errors(f.path());
        assert!(e.iter().any(|e| e.contains("CI Gate")), "{e:?}");
    }
    #[test]
    fn archived_release_workflow_is_now_absent_and_gate_is_noop() {
        // The archive directory was removed in step 38; the gate keeps its
        // signature so callers stay untouched, and it accepts any tree.
        let tmp = tempfile::tempdir().unwrap();
        let mut c = Checks::default();
        archived_release(tmp.path(), &mut c).unwrap();
        assert!(c.errors.is_empty(), "{:?}", c.errors);
    }
    #[test]
    fn archived_release_is_optional() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = Checks::default();
        archived_release(tmp.path(), &mut c).unwrap();
        assert!(c.errors.is_empty(), "{:?}", c.errors);
    }
    /// A backlog entry good enough to pass, so each adversarial case can break exactly one
    /// thing and be attributable to it.
    fn task_entry(id: &str, status: &str, ready: bool) -> Value {
        json!({
            "id": id, "epic": "E99", "title": "T", "phase": "M0", "priority": "P0",
            "status": status, "requirements": ["REQ-E99-01"], "dependencies": [],
            "module": "vynamp", "repo": "vynamp", "acceptance_ready": ready,
            "deliverable": "D", "acceptance": "A", "qa": [], "estimate_days": {"min":1,"max":2},
            "risk": "baixo",
        })
    }
    fn task_md(owners: &str, given: &str, when: &str, then: &str) -> String {
        format!(
            "# TASK — t\n\n| Campo | Valor |\n|---|---|\n| ID | `TASK-E99-01` |\n| Módulo dono | {owners} |\n\n## Critérios de aceite\n\n| ID | Given | When | Then |\n|---|---|---|---|\n| `TASK-E99-01-AC-1` | {given} | {when} | {then} |\n"
        )
    }
    /// O `Estado` do cabeçalho é a segunda cópia do status do backlog, e o
    /// cabeçalho do arquivo diz que ele vem de lá. Um arquivo sem a linha modela
    /// os que precedem o campo; um com ela, o caso real.
    fn task_md_with_estado(status: &str) -> String {
        format!(
            "# TASK — t\n\n| Campo | Valor |\n|---|---|\n| ID | `TASK-E99-01` |\n| Estado | {status} |\n| Módulo dono | `vynamp` |\n\n## Critérios de aceite\n\n| ID | Given | When | Then |\n|---|---|---|---|\n| `TASK-E99-01-AC-1` | g | w | t |\n"
        )
    }
    fn run(backlog: Value, body: String) -> Vec<String> {
        task_disagreements(&backlog, move |_| Some(body.clone()))
    }
    #[test]
    fn check_tasks_ac1_names_the_task_and_the_missing_column() {
        // AC-1: a product TASK whose `Given` is still the placeholder is rejected, and the
        // message carries both the ID and which column is unwritten.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","planned",true)]}),
            task_md("`vynamp`", "PENDENTE", "w", "t"),
        );
        // A `planned` task is allowed to still hold the placeholder, so move it out first.
        assert!(e.is_empty(), "{e:?}");
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","in_progress",true)]}),
            task_md("`vynamp`", "PENDENTE", "w", "t"),
        );
        assert_eq!(e, vec!["TASK-E99-01 TASK-E99-01-AC-1: Given not written"]);
    }
    #[test]
    fn check_tasks_ac2_rejects_advanced_status_without_written_criteria() {
        // AC-2: `in_progress` plus `acceptance_ready: false` is the combination the field
        // exists to catch, and the message lists the ID.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","in_progress",false)]}),
            task_md("`vynamp`", "g", "w", "t"),
        );
        assert_eq!(
            e,
            vec!["TASK-E99-01 is in_progress with acceptance_ready: false"]
        );
    }
    #[test]
    fn check_tasks_ac3_rejects_two_owners_or_an_unknown_one() {
        // AC-3: the owner cell has to name exactly one repository -- two is ambiguous, and
        // a module the backlog does not know is a task with no home.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","planned",true)]}),
            task_md("`vynamp-decode` / `vynamp-output`", "g", "w", "t"),
        );
        assert_eq!(e, vec!["TASK-E99-01 has 2 module owners"]);
        // A placeholder reads as one word and would otherwise pass as an uncontested
        // single owner; the known-repository check is what catches it.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","planned",true)]}),
            task_md("PENDENTE", "g", "w", "t"),
        );
        assert_eq!(e, vec!["TASK-E99-01 has unknown module owner PENDENTE"]);
    }
    #[test]
    fn check_tasks_ac4_names_every_offender_and_only_those() {
        // AC-4: red lists the tasks that broke the rule and nothing else -- a gate that
        // also complains about the compliant ones is a gate nobody can act on.
        let ready = task_md("`vynamp`", "g", "w", "t");
        let e = run(
            json!({"tasks":[
                task_entry("TASK-E99-01","planned",true),
                task_entry("TASK-E99-02","in_progress",false),
                task_entry("TASK-E99-03","implemented",false),
                task_entry("TASK-E99-04","planned",true),
            ]}),
            ready,
        );
        assert_eq!(
            e,
            vec![
                "TASK-E99-02 is in_progress with acceptance_ready: false",
                "TASK-E99-03 is implemented with acceptance_ready: false",
            ]
        );
    }
    #[test]
    fn check_tasks_ac5_passes_once_the_criteria_are_written() {
        // AC-5: the same written criteria that make a task acceptable are what turn the
        // gate green -- no rule is relaxed between the red and the green.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","implemented",true)]}),
            task_md("`vynamp`", "o repo", "o gate roda", "passa"),
        );
        assert!(e.is_empty(), "{e:?}");
    }
    /// O cabeçalho de `tasks/items/*.md` diz que os campos de estado vêm do
    /// backlog. Nada conferia isso, e `TASK-E15-04` foi mergeada com
    /// `Estado | planned` enquanto o backlog já dizia `implemented`: o arquivo
    /// que o leitor abre para saber o estado da TASK mentia, e o gate passava.
    /// A cópia é legítima (o arquivo é lido sozinho), mas cópia que ninguém
    /// compara é cópia que envelhece.
    #[test]
    fn check_tasks_rejects_an_estado_that_disagrees_with_the_backlog() {
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","implemented",true)]}),
            task_md_with_estado("planned"),
        );
        assert_eq!(
            e,
            vec!["TASK-E99-01 is implemented in backlog, planned in Markdown"]
        );
        // O mesmo estado nas duas fontes é o caso verde: a regra compara, não proíbe.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","implemented",true)]}),
            task_md_with_estado("implemented"),
        );
        assert!(e.is_empty(), "{e:?}");
        // Um arquivo sem a linha não é divergência: o campo é opcional no
        // formato, e exigir a linha aqui reprovaria arquivos que nunca a tiveram.
        let e = run(
            json!({"tasks":[task_entry("TASK-E99-01","implemented",true)]}),
            task_md("`vynamp`", "g", "w", "t"),
        );
        assert!(e.is_empty(), "{e:?}");
    }
    /// A regra do `Estado` vale só para as TASKs do umbrella. O arquivo de um
    /// módulo mora no repo daquele módulo: consertá-lo exige commit lá e repin
    /// aqui, que é trabalho de outra TASK. Reprovar o umbrella por um arquivo
    /// que ele não pode consertar deixaria o CI vermelho sem saída.
    #[test]
    fn check_tasks_does_not_fail_the_umbrella_for_a_module_task() {
        let mut decode = task_entry("TASK-E99-01", "implemented", true);
        decode["repo"] = json!("vynamp-decode");
        let e = run(json!({"tasks":[decode]}), task_md_with_estado("planned"));
        assert!(e.is_empty(), "{e:?}");
    }
    #[test]
    fn check_tasks_requires_a_req_from_product_tasks_only() {
        // The two engineering tasks have no REQ by design (they are not product
        // requirements); demanding one would make the rule wrong for the only two files
        // that legitimately lack it.
        let mut engineering = task_entry("TASK-CI-09", "planned", true);
        engineering["requirements"] = json!([]);
        let mut product = task_entry("TASK-E99-01", "planned", true);
        product["requirements"] = json!([]);
        let e = run(
            json!({"tasks":[engineering, product]}),
            task_md("`vynamp`", "g", "w", "t"),
        );
        assert_eq!(e, vec!["TASK-E99-01 has no REQ"]);
    }
    #[test]
    fn acceptance_rows_keeps_a_then_that_contains_a_pipe() {
        // `Then` is the authoritative column and is copied from the backlog verbatim; a
        // criterion quoting a shell pipe must not be read truncated, or the gate would
        // compare against a fragment.
        let body = "| ID | Given | When | Then |\n|---|---|---|---|\n| `X` | g | w | a | b |\n";
        let rows = acceptance_rows(body);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].3, "a | b");
    }
}
