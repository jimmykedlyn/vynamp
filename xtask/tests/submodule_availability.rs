use serde_json::{Value, json};
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("umbrella");
        fs::create_dir_all(&root).unwrap();
        Self { _temp: temp, root }
    }

    fn git(root: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env_remove("EMAIL")
            .env("GIT_CONFIG_GLOBAL", root.join(".no-global-gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", root)
            .env("USERPROFILE", root)
            .env("XDG_CONFIG_HOME", root);
        command.args([
            "-c",
            "user.name=Vynamp Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ]);
        let output = command.args(args).current_dir(root).output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn git_text(root: &Path, args: &[&str]) -> String {
        String::from_utf8(Self::git(root, args).stdout)
            .unwrap()
            .trim()
            .to_owned()
    }

    fn initialize_module_checkout(&self) {
        let source = self.root.join("source");
        fs::create_dir_all(&source).unwrap();
        Self::git(&source, &["init", "-q"]);
        Self::git(&source, &["config", "user.email", "test@example.invalid"]);
        Self::git(&source, &["config", "user.name", "Tooling Test"]);
        fs::write(source.join("README.md"), "synthetic module\n").unwrap();
        Self::git(&source, &["add", "README.md"]);
        Self::git(&source, &["commit", "-q", "-m", "module fixture"]);
        let sha = Self::git_text(&source, &["rev-parse", "HEAD"]);

        Self::git(&self.root, &["init", "-q"]);
        Self::git(
            &self.root,
            &["config", "user.email", "test@example.invalid"],
        );
        Self::git(&self.root, &["config", "user.name", "Tooling Test"]);
        fs::write(
            self.root.join(".gitmodules"),
            "[submodule \"libs/decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/vynamp-decode.git\n",
        )
        .unwrap();
        Self::git(&self.root, &["add", ".gitmodules"]);
        let entry = format!("160000,{sha},libs/decode");
        Self::git(
            &self.root,
            &["update-index", "--add", "--cacheinfo", &entry],
        );
        let checkout = self.root.join("libs/decode");
        fs::create_dir_all(checkout.parent().unwrap()).unwrap();
        Self::git(
            &source,
            &[
                "clone",
                "-q",
                "--no-hardlinks",
                source.to_str().unwrap(),
                checkout.to_str().unwrap(),
            ],
        );

        fs::create_dir_all(self.root.join("specs")).unwrap();
        fs::write(self.root.join("specs/TASK-CI-99.md"), "fixture spec\n").unwrap();
        fs::create_dir_all(self.root.join("tasks")).unwrap();
        fs::write(
            self.root.join("tasks/backlog.json"),
            json!({
                "tasks": [{
                    "id": "TASK-CI-99",
                    "repo": "vynamp-decode",
                    "module": "vynamp-decode",
                    "title": "Synthetic task",
                    "status": "planned",
                    "requirements": [],
                    "acceptance_ready": true,
                    "deliverable": "fixture",
                    "acceptance": "fixture",
                    "spec": "specs/TASK-CI-99.md"
                }]
            })
            .to_string(),
        )
        .unwrap();
    }

    fn copy_current_tracked_files(&self) {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let listing = Self::git(source, &["ls-files", "-z"]);
        for raw in listing
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            let relative = Path::new(std::str::from_utf8(raw).unwrap());
            if matches!(
                relative
                    .components()
                    .next()
                    .and_then(|part| part.as_os_str().to_str()),
                Some(".git" | "target" | "libs" | "apps" | "reference" | ".worktrees")
            ) {
                continue;
            }
            if relative
                .extension()
                .is_some_and(|extension| extension == "md")
                && !matches!(
                    relative.to_str(),
                    Some(
                        "INDEX.md"
                            | "product/03-requisitos.md"
                            | "quality/01-estrategia-testes.md"
                            | "design/01-sistema-visual.md"
                    )
                )
            {
                continue;
            }
            let input = source.join(relative);
            if !input.is_file() {
                continue;
            }
            let output = self.root.join(relative);
            fs::create_dir_all(output.parent().unwrap()).unwrap();
            fs::copy(input, output).unwrap();
        }
    }

    fn initialize_docs_fixture(&self) {
        self.copy_current_tracked_files();
        Self::git(&self.root, &["init", "-q"]);
        Self::git(
            &self.root,
            &["config", "user.email", "test@example.invalid"],
        );
        Self::git(&self.root, &["config", "user.name", "Tooling Test"]);
        for directory in ["specs", "product", "quality", "design", "tasks/items"] {
            fs::create_dir_all(self.root.join(directory)).unwrap();
        }
        fs::write(
            self.root.join("specs/TASK-CI-99.md"),
            "# TASK-CI-99 — Synthetic spec.\n",
        )
        .unwrap();
        fs::write(
            self.root.join("INDEX.md"),
            "# Fixture index\n\nINDEX.md\nproduct/03-requisitos.md\nquality/01-estrategia-testes.md\ndesign/01-sistema-visual.md\nspecs/TASK-CI-99.md\ntasks/items/TASK-CI-99.md\n",
        )
        .unwrap();
        fs::write(
            self.root.join("product/03-requisitos.md"),
            "# Requirements\n",
        )
        .unwrap();
        fs::write(
            self.root.join("quality/01-estrategia-testes.md"),
            "# QA strategy\n",
        )
        .unwrap();
        let tokens: Value =
            serde_json::from_slice(&fs::read(self.root.join("assets/design-tokens.json")).unwrap())
                .unwrap();
        let colors = tokens["colors"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(
            self.root.join("design/01-sistema-visual.md"),
            format!("# Design tokens\n\n{colors}\n"),
        )
        .unwrap();
        fs::create_dir_all(self.root.join("tasks/items")).unwrap();
        fs::write(
            self.root.join("tasks/items/TASK-CI-99.md"),
            "# TASK-CI-99 — Synthetic\n\n| ID | Given | When | Then |\n|---|---|---|---|\n| AC-1 | g | w | t |\n",
        )
        .unwrap();
        let mut tasks = vec![json!({
            "id": "TASK-CI-99",
            "repo": "vynamp",
            "module": "vynamp",
            "epic": "E99",
            "title": "Synthetic",
            "phase": "M0",
            "priority": "P0",
            "status": "planned",
            "requirements": [],
            "dependencies": [],
            "qa": [],
            "acceptance_ready": true,
            "deliverable": "Synthetic",
            "acceptance": "t",
            "estimate_days": {"min": 1, "max": 2},
            "risk": "low",
            "spec": "specs/TASK-CI-99.md"
        })];
        for id in ["TASK-E12-01", "TASK-E12-02", "TASK-E13-10", "TASK-E14-06"] {
            let task = json!({
                "id": id, "repo": "vynamp", "module": "vynamp", "epic": "E99",
                "title": id, "phase": "M0", "priority": "P0", "status": "planned",
                "requirements": [], "dependencies": [], "qa": [], "acceptance_ready": true,
                "deliverable": id, "acceptance": id, "spec": "specs/TASK-CI-99.md"
            });
            tasks.push(task);
            let path = format!("tasks/items/{id}.md");
            fs::write(self.root.join(&path), format!("# {id}\n\n{id}\n")).unwrap();
            let index = self.root.join("INDEX.md");
            let mut body = fs::read_to_string(&index).unwrap();
            body.push_str(&format!("{path}\n"));
            fs::write(index, body).unwrap();
        }
        let release = json!({
            "id": "TASK-E10-10", "repo": "vynamp", "module": "vynamp", "epic": "E99",
            "title": "TASK-E10-10", "phase": "M0", "priority": "P0", "status": "planned",
            "requirements": [], "dependencies": ["TASK-E14-06"], "qa": [],
            "acceptance_ready": true, "deliverable": "TASK-E10-10", "acceptance": "TASK-E10-10",
            "spec": "specs/TASK-CI-99.md"
        });
        tasks.push(release);
        fs::write(
            self.root.join("tasks/items/TASK-E10-10.md"),
            "# TASK-E10-10\n\nTASK-E10-10\n",
        )
        .unwrap();
        let mut index = fs::read_to_string(self.root.join("INDEX.md")).unwrap();
        index.push_str("tasks/items/TASK-E10-10.md\n");
        fs::write(self.root.join("INDEX.md"), index).unwrap();
        fs::write(
            self.root.join("tasks/backlog.json"),
            json!({
                "spec_version": "0.7.0",
                "tasks": tasks
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            self.root.join(".gitmodules"),
            "[submodule \"libs/decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/vynamp-decode.git\n",
        )
        .unwrap();
    }

    fn add_module_gitlink(&self, files: &[(&str, &str)], checkout: bool) {
        let files = files
            .iter()
            .map(|(path, body)| (*path, body.as_bytes()))
            .collect::<Vec<_>>();
        self.add_module_gitlink_bytes(&files, checkout);
    }

    fn add_module_gitlink_bytes(&self, files: &[(&str, &[u8])], checkout: bool) {
        let source = self._temp.path().join("module-source");
        fs::create_dir_all(&source).unwrap();
        Self::git(&source, &["init", "-q"]);
        Self::git(&source, &["config", "user.email", "test@example.invalid"]);
        Self::git(&source, &["config", "user.name", "Tooling Test"]);
        for (path, body) in files {
            let file = source.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, body).unwrap();
        }
        Self::git(&source, &["add", "."]);
        Self::git(&source, &["commit", "-q", "-m", "module fixture"]);
        let sha = Self::git_text(&source, &["rev-parse", "HEAD"]);
        let entry = format!("160000,{sha},libs/decode");
        Self::git(
            &self.root,
            &["update-index", "--add", "--cacheinfo", &entry],
        );
        if checkout {
            let destination = self.root.join("libs/decode");
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            Self::git(
                &source,
                &[
                    "clone",
                    "-q",
                    "--no-hardlinks",
                    source.to_str().unwrap(),
                    destination.to_str().unwrap(),
                ],
            );
        }
    }

    fn add_probe_link(&self, target: &str) {
        let index = self.root.join("INDEX.md");
        let mut body = fs::read_to_string(&index).unwrap();
        body.push_str(&format!("\n[probe target]({target})\n"));
        fs::write(index, body).unwrap();
    }

    fn run_xtask(&self, args: &[&OsStr]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command.env_remove("EMAIL");
        command
            .arg("--root")
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap()
    }
}

#[test]
fn fixture_git_does_not_inherit_email_and_commits_with_synthetic_identity() {
    const CHILD_MARKER: &str = "VYNAMP_FIXTURE_EMAIL_TEST_CHILD";
    const INHERITED_EMAIL: &str = "inherited@example.invalid";

    if std::env::var_os(CHILD_MARKER).is_none() {
        // The test harness executable is the process that owns this test.
        let executable = std::env::current_exe().unwrap();
        // The child process is expected to start successfully in this test environment.
        let output = Command::new(executable)
            .arg("--exact")
            .arg("fixture_git_does_not_inherit_email_and_commits_with_synthetic_identity")
            .arg("--nocapture")
            .env(CHILD_MARKER, "1")
            .env("EMAIL", INHERITED_EMAIL)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let fixture = Fixture::new();
    Fixture::git(&fixture.root, &["init", "-q"]);
    let output = Fixture::git(
        &fixture.root,
        &[
            "-c",
            "alias.email-probe=!printf '%s' \"$EMAIL\"",
            "email-probe",
        ],
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");

    fs::write(fixture.root.join("README.md"), "synthetic fixture\n").unwrap();
    Fixture::git(&fixture.root, &["add", "README.md"]);
    Fixture::git(&fixture.root, &["commit", "-q", "-m", "fixture identity"]);
    assert_eq!(
        Fixture::git_text(&fixture.root, &["show", "-s", "--format=%ae", "HEAD"]),
        "fixture@example.invalid"
    );
}

#[test]
fn check_docs_rejects_umbrella_worktree_as_submodule_checkout() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_probe_link("libs/decode/INDEX.md");
    Fixture::git(&fixture.root, &["add", "-A"]);
    Fixture::git(&fixture.root, &["commit", "-q", "-m", "umbrella fixture"]);
    let sha = Fixture::git_text(&fixture.root, &["rev-parse", "HEAD"]);
    let checkout = fixture.root.join("libs/decode");
    fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    Fixture::git(
        &fixture.root,
        &[
            "worktree",
            "add",
            "--detach",
            checkout.to_str().unwrap(),
            &sha,
        ],
    );
    Fixture::git(
        &fixture.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},libs/decode"),
        ],
    );

    assert_eq!(
        PathBuf::from(Fixture::git_text(
            &checkout,
            &["rev-parse", "--show-toplevel"]
        ))
        .canonicalize()
        .unwrap(),
        checkout.canonicalize().unwrap()
    );
    assert_eq!(Fixture::git_text(&checkout, &["rev-parse", "HEAD"]), sha);
    let checkout_common_dir = PathBuf::from(Fixture::git_text(
        &checkout,
        &["rev-parse", "--git-common-dir"],
    ));
    let umbrella_common_dir = PathBuf::from(Fixture::git_text(
        &fixture.root,
        &["rev-parse", "--git-common-dir"],
    ));
    assert_eq!(
        if checkout_common_dir.is_absolute() {
            checkout_common_dir.canonicalize().unwrap()
        } else {
            checkout.join(checkout_common_dir).canonicalize().unwrap()
        },
        if umbrella_common_dir.is_absolute() {
            umbrella_common_dir.canonicalize().unwrap()
        } else {
            fixture
                .root
                .join(umbrella_common_dir)
                .canonicalize()
                .unwrap()
        }
    );

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(
        !output.status.success(),
        "umbrella worktree metadata was accepted as a submodule checkout"
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnosis = report["inconclusive"].to_string();
    assert!(diagnosis.contains("checkout_partial"), "{report:#}");
    assert!(diagnosis.contains("libs/decode"), "{report:#}");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md"),
        "{report:#}"
    );
}

#[test]
fn check_docs_rejects_checkout_gitfile_redirected_to_another_submodule() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let source = fixture._temp.path().join("shared-module-source");
    fs::create_dir_all(source.join("docs")).unwrap();
    Fixture::git(&source, &["init", "-q"]);
    Fixture::git(&source, &["config", "user.email", "test@example.invalid"]);
    Fixture::git(&source, &["config", "user.name", "Tooling Test"]);
    fs::write(source.join("docs/present.md"), "shared module tree\n").unwrap();
    Fixture::git(&source, &["add", "."]);
    Fixture::git(&source, &["commit", "-q", "-m", "shared module fixture"]);
    for path in ["libs/one", "libs/two"] {
        Fixture::git(
            &fixture.root,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                source.to_str().unwrap(),
                path,
            ],
        );
    }
    fixture.add_probe_link("libs/one/docs/present.md");

    let one = fixture.root.join("libs/one");
    let two = fixture.root.join("libs/two");
    let sha_one = Fixture::git_text(&one, &["rev-parse", "HEAD"]);
    let sha_two = Fixture::git_text(&two, &["rev-parse", "HEAD"]);
    assert_eq!(
        sha_one, sha_two,
        "the adversarial gitdirs need the same gitlink SHA"
    );

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);
    assert!(
        output.status.success(),
        "both registered submodules should initially pass; stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );

    let git_dir_two = Fixture::git_text(&two, &["rev-parse", "--absolute-git-dir"]);
    Fixture::git(
        &fixture.root,
        &[
            "--git-dir",
            &git_dir_two,
            "config",
            "core.worktree",
            one.to_str().unwrap(),
        ],
    );
    fs::copy(two.join(".git"), one.join(".git")).unwrap();
    assert_eq!(
        Fixture::git_text(&one, &["rev-parse", "--absolute-git-dir"]),
        git_dir_two
    );
    assert_eq!(Fixture::git_text(&one, &["rev-parse", "HEAD"]), sha_one);
    assert_eq!(
        PathBuf::from(Fixture::git_text(&one, &["rev-parse", "--show-toplevel"]))
            .canonicalize()
            .unwrap(),
        one.canonicalize().unwrap()
    );

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(
        !output.status.success(),
        "checkout gitfile redirected to another registered submodule was accepted"
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnosis = report["inconclusive"].to_string();
    assert!(diagnosis.contains("checkout_partial"), "{report:#}");
    assert!(diagnosis.contains("libs/one"), "{report:#}");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md"),
        "{report:#}"
    );
}

#[test]
fn check_docs_accepts_legitimate_submodule_gitfile_metadata() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let source = fixture._temp.path().join("real-module-source");
    fs::create_dir_all(&source).unwrap();
    Fixture::git(&source, &["init", "-q"]);
    Fixture::git(&source, &["config", "user.email", "test@example.invalid"]);
    Fixture::git(&source, &["config", "user.name", "Tooling Test"]);
    fs::create_dir_all(source.join("docs")).unwrap();
    fs::write(source.join("docs/present.md"), "present in module\n").unwrap();
    Fixture::git(&source, &["add", "."]);
    Fixture::git(&source, &["commit", "-q", "-m", "module fixture"]);
    Fixture::git(
        &fixture.root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            source.to_str().unwrap(),
            "libs/decode",
        ],
    );
    fixture.add_probe_link("libs/decode/docs/present.md");

    assert!(fixture.root.join("libs/decode/.git").is_file());
    assert_eq!(
        PathBuf::from(Fixture::git_text(
            &fixture.root.join("libs/decode"),
            &["rev-parse", "--show-superproject-working-tree"]
        ))
        .canonicalize()
        .unwrap(),
        fixture.root.canonicalize().unwrap()
    );
    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(
        output.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "passed", "{report:#}");
    assert!(
        report["errors"].as_array().unwrap().is_empty(),
        "{report:#}"
    );
    assert!(
        report["inconclusive"].as_array().unwrap().is_empty(),
        "{report:#}"
    );
}

#[test]
fn check_docs_public_command_reports_absent_submodule_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("README.md", "synthetic module\n")], false);
    fixture.add_probe_link("libs/decode/docs/available.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnosis = report["inconclusive"].to_string();
    assert!(diagnosis.contains("submodule_unavailable"), "{report:#}");
    assert!(diagnosis.contains("INDEX.md"), "{report:#}");
    assert!(
        diagnosis.contains("libs/decode/docs/available.md"),
        "{report:#}"
    );
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md")
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Inconclusive [submodule_unavailable]"));
    assert!(stderr.contains("Specification validation failed"));
}

#[test]
fn check_docs_public_command_reports_absent_target_in_verified_gitlink_tree() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.md", "present in tree\n")], true);
    fixture.add_probe_link("libs/decode/docs/absent.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "failed", "{report:#}");
    assert!(
        report["errors"]
            .to_string()
            .contains("Missing link INDEX.md: libs/decode/docs/absent.md"),
        "{report:#}"
    );
    assert!(report["inconclusive"].as_array().unwrap().is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Specification validation failed"));
}

#[test]
fn check_docs_public_command_reports_invalid_gitmodules_for_link_target() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let gitmodules_path = fixture.root.join(".gitmodules");
    let gitmodules = fs::read_to_string(&gitmodules_path).unwrap();
    fs::write(
        gitmodules_path,
        format!(
            "{gitmodules}[submodule \"duplicate-decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/duplicate.git\n"
        ),
    )
    .unwrap();
    fixture.add_module_gitlink(&[("docs/present.md", "synthetic destination\n")], false);
    let target = fixture.root.join("libs/decode/docs/present.md");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "synthetic destination\n").unwrap();
    fixture.add_probe_link("libs/decode/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    assert!(report["errors"].to_string().contains("gitmodules_invalid"));
    assert!(report["errors"].to_string().contains("INDEX.md"));
    assert!(report["errors"].to_string().contains("present.md"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Specification validation failed"));
}

#[test]
fn check_docs_reports_unreadable_gitmodules_for_an_existing_submodule_link() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.txt", "versioned target\n")], false);
    fs::remove_file(fixture.root.join(".gitmodules")).unwrap();
    fs::create_dir(fixture.root.join(".gitmodules")).unwrap();
    let target = fixture.root.join("libs/decode/docs/present.txt");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "materialized but unverifiable target\n").unwrap();
    fixture.add_probe_link("libs/decode/docs/present.txt");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["document"] == "INDEX.md")
        .expect("the affected document must be identified");
    assert_eq!(diagnostic["category"], "gitmodules_invalid");
    assert_eq!(diagnostic["repository"], "unknown");
    assert!(diagnostic["path"].is_null());
    assert_eq!(diagnostic["target"], "libs/decode/docs/present.txt");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md")
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Inconclusive [gitmodules_invalid]"));
    assert!(stderr.contains("INDEX.md"));
}

#[test]
fn check_docs_does_not_ignore_global_gitmodules_issue_for_known_submodule_link() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.md", "versioned target\n")], true);
    let gitmodules_path = fixture.root.join(".gitmodules");
    let gitmodules = fs::read_to_string(&gitmodules_path).unwrap();
    let gitmodules = format!(
        "{gitmodules}[submodule \"broken-mapping\"]\n\turl = https://example.invalid/vynamp-broken.git\n"
    );
    fs::write(gitmodules_path, gitmodules).unwrap();
    fixture.add_probe_link("libs/decode/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["document"] == "INDEX.md")
        .unwrap_or_else(|| {
            panic!(
                "the affected document must be named: {report:#}; stderr={}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    assert_eq!(diagnostic["category"], "gitmodules_invalid");
    assert_eq!(diagnostic["path"], "libs/decode");
    assert_eq!(diagnostic["target"], "libs/decode/docs/present.md");
    assert!(report["errors"].to_string().contains("gitmodules_invalid"));
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md")
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Inconclusive [gitmodules_invalid]"));
    assert!(stderr.contains("INDEX.md"));
}

#[test]
fn check_docs_ignores_non_submodule_sections_in_gitmodules() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.md", "# Present target\n")], true);
    let checkout = fixture.root.join("libs/decode");
    let sha = Fixture::git_text(&checkout, &["rev-parse", "HEAD"]);
    let gitmodules_path = fixture.root.join(".gitmodules");
    let config = "[core]\n\trepositoryformatversion = 0\n[submodule \"libs/decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/vynamp-decode.git\n[core]\n\tbare = false\n";
    fs::write(&gitmodules_path, config).unwrap();
    let parsed = Fixture::git(
        &fixture.root,
        &["config", "--file", ".gitmodules", "--null", "--list"],
    );
    assert!(
        parsed.status.success(),
        "fixture must be valid Git config: {}",
        String::from_utf8_lossy(&parsed.stderr)
    );
    Fixture::git(&checkout, &["checkout", "--detach", &sha]);
    fixture.add_probe_link("libs/decode/docs/present.md");
    fixture.add_probe_link("missing-local.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "failed", "{report:#}");
    assert!(
        report["errors"]
            .to_string()
            .contains("Missing link INDEX.md: missing-local.md"),
        "{report:#}"
    );
    assert!(
        report["inconclusive"].as_array().unwrap().is_empty(),
        "{report:#}"
    );
    assert!(
        !report["errors"]
            .to_string()
            .contains("libs/decode/docs/present.md"),
        "{report:#}"
    );
}

#[test]
fn check_docs_parses_git_config_quoted_and_continued_submodule_values() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.md", "versioned target\n")], true);
    let config = r#"[submodule "decode\"module"]
	path = "libs/deco\
de"
	url = "https://example.invalid/group\"name/vynamp-decode.git"
"#;
    fs::write(fixture.root.join(".gitmodules"), config).unwrap();
    let parsed = Fixture::git(
        &fixture.root,
        &["config", "--file", ".gitmodules", "--null", "--list"],
    );
    assert!(
        parsed.status.success(),
        "fixture must be valid Git config: {}",
        String::from_utf8_lossy(&parsed.stderr)
    );
    let values = String::from_utf8(parsed.stdout).unwrap();
    assert!(
        values.contains("libs/decode\0"),
        "Git should fold the continuation: {values:?}"
    );
    let checkout = fixture.root.join("libs/decode");
    fs::write(checkout.join("docs/present.md"), "# Present target\n").unwrap();
    let module = Fixture::git(&checkout, &["add", "docs/present.md"]);
    assert!(module.status.success());
    let module = Fixture::git(&checkout, &["commit", "-q", "-m", "materialize target"]);
    assert!(module.status.success());
    let sha = Fixture::git_text(&checkout, &["rev-parse", "HEAD"]);
    let entry = format!("160000,{sha},libs/decode");
    Fixture::git(
        &fixture.root,
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    fs::write(
        fixture.root.join("libs/decode/docs/present.md"),
        "# Present target\n",
    )
    .unwrap();
    fixture.add_probe_link("libs/decode/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert!(
        output.status.success(),
        "{report:#}; {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["result"], "passed", "{report:#}");
    assert!(
        report["inconclusive"].as_array().unwrap().is_empty(),
        "{report:#}"
    );
}

#[test]
fn check_docs_does_not_report_absent_target_for_modified_checkout_file() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(
        &[
            ("README.md", "original\n"),
            ("docs/present.md", "present\n"),
        ],
        true,
    );
    fs::write(
        fixture.root.join("libs/decode/README.md"),
        "modified locally\n",
    )
    .unwrap();
    fixture.add_probe_link("libs/decode/docs/absent.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["document"] == "INDEX.md")
        .expect("diagnostic must name affected document");
    assert_eq!(diagnostic["category"], "checkout_partial", "{report:#}");
    assert_eq!(diagnostic["path"], "libs/decode");
    assert_eq!(diagnostic["target"], "libs/decode/docs/absent.md");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md"),
        "{report:#}"
    );
}

#[test]
fn check_docs_reports_unreadable_versioned_task_markdown_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let backlog_path = fixture.root.join("tasks/backlog.json");
    let mut backlog: Value = serde_json::from_slice(&fs::read(&backlog_path).unwrap()).unwrap();
    backlog["tasks"][0]["repo"] = json!("vynamp-decode");
    backlog["tasks"][0]["module"] = json!("vynamp-decode");
    fs::write(backlog_path, backlog.to_string()).unwrap();
    fixture.add_module_gitlink_bytes(&[("tasks/items/TASK-CI-99.md", &[0xff, 0xfe])], true);
    fixture.add_probe_link("libs/decode/tasks/items/TASK-CI-99.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["task_id"] == "TASK-CI-99")
        .expect("diagnostic must name affected TASK");
    assert_eq!(diagnostic["category"], "checkout_partial", "{report:#}");
    assert!(
        diagnostic["details"]
            .as_str()
            .unwrap()
            .contains("versioned task Markdown is not readable"),
        "{report:#}"
    );
    assert!(
        !report["errors"]
            .to_string()
            .contains("TASK-CI-99 task file absent"),
        "{report:#}"
    );
}

#[test]
fn check_docs_reports_directory_at_versioned_task_path_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let backlog_path = fixture.root.join("tasks/backlog.json");
    let mut backlog: Value = serde_json::from_slice(&fs::read(&backlog_path).unwrap()).unwrap();
    backlog["tasks"][0]["repo"] = json!("vynamp-decode");
    backlog["tasks"][0]["module"] = json!("vynamp-decode");
    fs::write(backlog_path, backlog.to_string()).unwrap();
    let source = fixture._temp.path().join("directory-module-source");
    fs::create_dir_all(&source).unwrap();
    Fixture::git(&source, &["init", "-q"]);
    Fixture::git(&source, &["config", "user.email", "test@example.invalid"]);
    Fixture::git(&source, &["config", "user.name", "Tooling Test"]);
    fs::create_dir_all(source.join("tasks/items/TASK-CI-99.md")).unwrap();
    fs::write(
        source.join("tasks/items/TASK-CI-99.md/child.txt"),
        "directory target\n",
    )
    .unwrap();
    Fixture::git(&source, &["add", "."]);
    Fixture::git(
        &source,
        &["commit", "-q", "-m", "directory at task markdown path"],
    );
    let sha = Fixture::git_text(&source, &["rev-parse", "HEAD"]);
    let entry = format!("160000,{sha},libs/decode");
    Fixture::git(
        &fixture.root,
        &["update-index", "--add", "--cacheinfo", &entry],
    );
    let checkout = fixture.root.join("libs/decode");
    fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    Fixture::git(
        &source,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            source.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
    );
    fixture.add_probe_link("libs/decode/tasks/items/TASK-CI-99.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["task_id"] == "TASK-CI-99")
        .expect("diagnostic must name affected TASK");
    assert_eq!(diagnostic["category"], "checkout_partial", "{report:#}");
    assert!(
        diagnostic["details"]
            .as_str()
            .unwrap()
            .contains("versioned task Markdown is not readable"),
        "{report:#}"
    );
    assert!(
        !report["errors"]
            .to_string()
            .contains("TASK-CI-99 task file absent"),
        "{report:#}"
    );
}

#[test]
fn check_docs_public_command_accepts_a_present_versioned_submodule_target() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(&[("docs/present.md", "versioned target\n")], true);
    fixture.add_probe_link("libs/decode/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert!(
        output.status.success(),
        "{report:#}; {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["result"], "passed", "{report:#}");
    assert!(
        report["inconclusive"].as_array().is_none_or(Vec::is_empty),
        "{report:#}"
    );
    assert_eq!(report["errors"], json!([]), "{report:#}");
    assert!(String::from_utf8_lossy(&output.stderr).is_empty());
}

fn assert_public_check_docs_unavailable_checkout(scenario: &str, expected_category: &str) {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    fixture.add_module_gitlink(
        &[
            ("docs/present.md", "versioned target\n"),
            ("README.md", "readme\n"),
        ],
        true,
    );
    let checkout = fixture.root.join("libs/decode");
    if scenario == "divergent" {
        fs::write(checkout.join("README.md"), "changed checkout\n").unwrap();
        Fixture::git(&checkout, &["add", "README.md"]);
        Fixture::git(&checkout, &["commit", "-q", "-m", "divergent checkout"]);
    } else {
        fs::remove_file(checkout.join("README.md")).unwrap();
    }
    fixture.add_probe_link("libs/decode/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success(), "{scenario} checkout passed");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["document"] == "INDEX.md")
        .unwrap_or_else(|| {
            panic!(
                "the affected document must be named: {report:#}; stderr={}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
    assert_eq!(diagnostic["category"], expected_category, "{report:#}");
    assert_eq!(diagnostic["path"], "libs/decode");
    assert_eq!(diagnostic["target"], "libs/decode/docs/present.md");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md")
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(&format!("Inconclusive [{expected_category}]")));
    assert!(stderr.contains("INDEX.md"));
}

#[test]
fn check_docs_public_command_reports_divergent_checkout_as_inconclusive() {
    assert_public_check_docs_unavailable_checkout("divergent", "checkout_divergent");
}

#[test]
fn check_docs_public_command_reports_partial_checkout_as_inconclusive() {
    assert_public_check_docs_unavailable_checkout("partial", "checkout_partial");
}

#[test]
fn check_docs_keeps_missing_spec_separate_from_submodule_availability() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let backlog_path = fixture.root.join("tasks/backlog.json");
    let mut backlog: Value = serde_json::from_slice(&fs::read(&backlog_path).unwrap()).unwrap();
    backlog["tasks"][0]["repo"] = json!("vynamp-decode");
    fs::write(backlog_path, backlog.to_string()).unwrap();
    fs::remove_file(fixture.root.join("specs/TASK-CI-99.md")).unwrap();
    fixture.add_module_gitlink(&[("README.md", "synthetic module\n")], false);

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    assert!(
        report["inconclusive"]
            .to_string()
            .contains("submodule_unavailable")
    );
    assert!(report["inconclusive"].to_string().contains("TASK-CI-99"));
    assert!(
        report["errors"]
            .to_string()
            .contains("Missing spec TASK-CI-99")
    );
    assert!(
        !report["errors"]
            .to_string()
            .contains("TASK-CI-99 task file absent")
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Inconclusive [submodule_unavailable]"));
    assert!(stderr.contains("Specification validation failed"));
}

#[test]
fn check_tasks_public_command_prints_inconclusive_json_and_text_and_fails() {
    let fixture = Fixture::new();
    fixture.initialize_module_checkout();
    fs::remove_dir_all(fixture.root.join("libs/decode")).unwrap();

    let output = fixture.run_xtask(&[OsStr::new("check-tasks")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive");
    assert_eq!(
        report["inconclusive"][0]["category"],
        "submodule_unavailable"
    );
    assert_eq!(report["inconclusive"][0]["task_id"], "TASK-CI-99");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Inconclusive [submodule_unavailable]"));
    assert!(stderr.contains("TASK-CI-99"));
    assert!(stderr.contains("Task validation failed"));
}

#[test]
fn check_docs_reports_nested_submodule_mapping_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();

    let nested_source = fixture._temp.path().join("nested-source");
    fs::create_dir_all(&nested_source).unwrap();
    Fixture::git(&nested_source, &["init", "-q"]);
    Fixture::git(
        &nested_source,
        &["config", "user.email", "test@example.invalid"],
    );
    Fixture::git(&nested_source, &["config", "user.name", "Tooling Test"]);
    fs::create_dir_all(nested_source.join("docs")).unwrap();
    fs::write(nested_source.join("docs/present.md"), "nested target\n").unwrap();
    Fixture::git(&nested_source, &["add", "."]);
    Fixture::git(
        &nested_source,
        &["commit", "-q", "-m", "nested module fixture"],
    );
    let nested_sha = Fixture::git_text(&nested_source, &["rev-parse", "HEAD"]);

    let module_source = fixture._temp.path().join("module-source");
    fs::create_dir_all(&module_source).unwrap();
    Fixture::git(&module_source, &["init", "-q"]);
    Fixture::git(
        &module_source,
        &["config", "user.email", "test@example.invalid"],
    );
    Fixture::git(&module_source, &["config", "user.name", "Tooling Test"]);
    fs::write(module_source.join("README.md"), "outer module\n").unwrap();
    Fixture::git(&module_source, &["add", "README.md"]);
    let nested_entry = format!("160000,{nested_sha},vendor/nested");
    Fixture::git(
        &module_source,
        &["update-index", "--add", "--cacheinfo", &nested_entry],
    );
    Fixture::git(
        &module_source,
        &["commit", "-q", "-m", "outer module fixture"],
    );
    let module_sha = Fixture::git_text(&module_source, &["rev-parse", "HEAD"]);
    let module_entry = format!("160000,{module_sha},libs/decode");
    Fixture::git(
        &fixture.root,
        &["update-index", "--add", "--cacheinfo", &module_entry],
    );
    let checkout = fixture.root.join("libs/decode");
    fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    Fixture::git(
        &module_source,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            module_source.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
    );

    let gitmodules = fixture.root.join(".gitmodules");
    let mut mappings = fs::read_to_string(&gitmodules).unwrap();
    mappings.push_str(
        "[submodule \"libs/decode/vendor/nested\"]\n\tpath = libs/decode/vendor/nested\n\turl = https://example.invalid/nested.git\n",
    );
    fs::write(gitmodules, mappings).unwrap();
    fixture.add_probe_link("libs/decode/vendor/nested/docs/present.md");

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(
        !output.status.success(),
        "nested mapping was silently accepted"
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    let diagnostic = report["inconclusive"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["document"] == "INDEX.md")
        .expect("affected document must be named");
    assert_eq!(diagnostic["category"], "gitmodules_invalid");
    assert_eq!(
        diagnostic["target"],
        "libs/decode/vendor/nested/docs/present.md"
    );
    let details = diagnostic["details"].as_str().unwrap();
    assert!(details.contains("libs/decode"), "{details}");
    assert!(details.contains("libs/decode/vendor/nested"), "{details}");
    assert!(
        !report["errors"]
            .to_string()
            .contains("Missing link INDEX.md")
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("Inconclusive [gitmodules_invalid]"));
}

#[test]
fn check_docs_reports_task_mapping_ambiguity_in_json() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();

    let backlog_path = fixture.root.join("tasks/backlog.json");
    let mut backlog: Value = serde_json::from_slice(&fs::read(&backlog_path).unwrap()).unwrap();
    backlog["tasks"][0]["repo"] = json!("vynamp-decode");
    fs::write(&backlog_path, backlog.to_string()).unwrap();
    let gitmodules_path = fixture.root.join(".gitmodules");
    let gitmodules = fs::read_to_string(&gitmodules_path).unwrap();
    fs::write(
        gitmodules_path,
        format!(
            "{gitmodules}[submodule \"duplicate-decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/duplicate.git\n"
        ),
    )
    .unwrap();

    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "report parse failed: {error}; stdout={}; stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    assert!(
        report["inconclusive"]
            .to_string()
            .contains("gitmodules_invalid")
    );
    assert!(report["inconclusive"].to_string().contains("TASK-CI-99"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Inconclusive [gitmodules_invalid]"));
}

#[test]
fn check_tasks_public_command_prints_json_and_fails_for_absent_gitlink_task() {
    let fixture = Fixture::new();
    fixture.initialize_module_checkout();

    let output = fixture.run_xtask(&[OsStr::new("check-tasks")]);

    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "failed");
    assert!(
        report["errors"]
            .to_string()
            .contains("TASK-CI-99 task file absent")
    );
    assert!(!report["errors"].to_string().contains("Missing spec"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Task validation failed"));
}

#[test]
fn check_docs_reports_local_symlink_diverging_from_versioned_target_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let source = fixture._temp.path().join("symlink-module-source");
    fs::create_dir_all(source.join("docs")).unwrap();
    fs::write(source.join("docs/real.md"), "real target\n").unwrap();
    fs::write(source.join("docs/falso.md"), "false target\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("real.md", source.join("docs/link.md")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file("real.md", source.join("docs/link.md")).unwrap();
    Fixture::git(&source, &["init", "-q"]);
    Fixture::git(&source, &["config", "user.email", "test@example.invalid"]);
    Fixture::git(&source, &["config", "user.name", "Tooling Test"]);
    Fixture::git(&source, &["add", "."]);
    Fixture::git(&source, &["commit", "-q", "-m", "module fixture"]);
    let checkout = fixture.root.join("libs/decode");
    fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    Fixture::git(
        &source,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            source.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
    );
    let sha = Fixture::git_text(&checkout, &["rev-parse", "HEAD"]);
    Fixture::git(
        &fixture.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},libs/decode"),
        ],
    );
    fs::remove_file(checkout.join("docs/link.md")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("falso.md", checkout.join("docs/link.md")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file("falso.md", checkout.join("docs/link.md")).unwrap();
    fixture.add_probe_link("libs/decode/docs/link.md");
    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    assert!(
        report["inconclusive"]
            .to_string()
            .contains("checkout_partial")
    );
}

#[test]
fn check_docs_reports_symlink_target_with_trailing_space_as_inconclusive() {
    let fixture = Fixture::new();
    fixture.initialize_docs_fixture();
    let source = fixture._temp.path().join("symlink-space-module-source");
    fs::create_dir_all(source.join("docs")).unwrap();
    fs::write(source.join("docs/real.md"), "real target\n").unwrap();
    fs::write(source.join("docs/real.md "), "real target with space\n").unwrap();
    // The versioned link target carries a trailing space that the tree blob keeps.
    #[cfg(unix)]
    std::os::unix::fs::symlink("real.md ", source.join("docs/link.md")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file("real.md ", source.join("docs/link.md")).unwrap();
    Fixture::git(&source, &["init", "-q"]);
    Fixture::git(&source, &["config", "user.email", "test@example.invalid"]);
    Fixture::git(&source, &["config", "user.name", "Tooling Test"]);
    Fixture::git(&source, &["add", "."]);
    Fixture::git(&source, &["commit", "-q", "-m", "module fixture"]);
    let checkout = fixture.root.join("libs/decode");
    fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    Fixture::git(
        &source,
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            source.to_str().unwrap(),
            checkout.to_str().unwrap(),
        ],
    );
    let sha = Fixture::git_text(&checkout, &["rev-parse", "HEAD"]);
    Fixture::git(
        &fixture.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},libs/decode"),
        ],
    );
    // The checkout link drops the trailing space; the comparison must notice byte-wise.
    fs::remove_file(checkout.join("docs/link.md")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("real.md", checkout.join("docs/link.md")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file("real.md", checkout.join("docs/link.md")).unwrap();
    fixture.add_probe_link("libs/decode/docs/link.md");
    let output = fixture.run_xtask(&[OsStr::new("check-docs")]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "inconclusive", "{report:#}");
    assert!(
        report["inconclusive"]
            .to_string()
            .contains("checkout_partial")
    );
}
