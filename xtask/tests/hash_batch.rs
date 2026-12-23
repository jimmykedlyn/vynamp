use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Runs `git` pinned to `root` and detached from any hook environment, mirroring
/// `util::local_git`. The helper is duplicated rather than imported because it
/// must also scrub test-process environment the library cannot touch.
fn git_text(root: &Path, args: &[&str]) -> String {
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
        .env("XDG_CONFIG_HOME", root)
        .args([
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
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A repository with tracked files whose worktree bytes differ from the blob
/// content (CRLF under a `text` attribute), so the test can tell content
/// filtering from a passthrough.
struct HashFixture {
    temp: tempfile::TempDir,
    paths: Vec<PathBuf>,
}

impl HashFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        git_text(&root, &["init", "-q"]);
        fs::write(root.join(".gitattributes"), "*.md text\n").unwrap();
        fs::write(root.join("a.md"), "alpha\r\nline two\r\n").unwrap();
        fs::create_dir_all(root.join("nested/deep")).unwrap();
        fs::write(root.join("nested/deep/b.md"), "bravo\r\n").unwrap();
        fs::write(
            root.join("nested/c.bin"),
            b"\x00\x01\x02\xFF\r\n".as_slice(),
        )
        .unwrap();
        Self {
            temp,
            paths: vec![
                PathBuf::from("a.md"),
                PathBuf::from("nested/deep/b.md"),
                PathBuf::from("nested/c.bin"),
            ],
        }
    }
}

/// Batch hashing must agree with the per-file `git hash-object --path <p> -- <p>`
/// invocation, including the CRLF filtering that `--path` applies.
#[test]
fn batch_hash_matches_per_file_hash_object() {
    let fixture = HashFixture::new();
    let root = fixture.temp.path();

    let batched = xtask::validate::batch_hash_worktree_blobs(root, &fixture.paths).unwrap();
    assert_eq!(batched.len(), fixture.paths.len());

    for (index, path) in fixture.paths.iter().enumerate() {
        let path_text = path.to_str().unwrap();
        let per_file = git_text(root, &["hash-object", "--path", path_text, "--", path_text]);
        assert_eq!(
            batched[index].as_deref().ok(),
            Some(per_file.as_str()),
            "batched hash for {path_text} diverges from per-file hash"
        );
    }
}

/// A path that vanished between listing and hashing must not poison the whole
/// batch: the entry comes back as an error and the others still hash.
#[test]
fn batch_hash_reports_missing_file_without_failing_the_batch() {
    let fixture = HashFixture::new();
    let root = fixture.temp.path();
    let mut paths = fixture.paths.clone();
    paths.insert(1, PathBuf::from("gone.md"));
    let batched = xtask::validate::batch_hash_worktree_blobs(root, &paths).unwrap();
    assert_eq!(batched.len(), 4);
    assert!(batched[0].is_ok(), "existing file must hash");
    assert!(batched[3].is_ok(), "existing file must hash");
    assert!(batched[1].is_err(), "missing file must surface as an error");
}

/// A submodule fixture with a two-commit history on `tasks/ITEM.md`.
struct ModuleFixture {
    temp: tempfile::TempDir,
    sha_one: String,
    sha_two: String,
}

impl ModuleFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let source = temp.path().join("source");
        fs::create_dir_all(&source).unwrap();
        git_text(&source, &["init", "-q"]);
        fs::create_dir_all(source.join("tasks")).unwrap();
        fs::write(source.join("tasks/ITEM.md"), "task\n").unwrap();
        git_text(&source, &["add", "."]);
        git_text(&source, &["commit", "-q", "-m", "one"]);
        let sha_one = git_text(&source, &["rev-parse", "HEAD"]);
        fs::write(source.join("tasks/ITEM.md"), "task changed\n").unwrap();
        git_text(&source, &["add", "."]);
        git_text(&source, &["commit", "-q", "-m", "two"]);
        let sha_two = git_text(&source, &["rev-parse", "HEAD"]);

        git_text(&root, &["init", "-q"]);
        fs::write(
            root.join(".gitmodules"),
            "[submodule \"libs/decode\"]\n\tpath = libs/decode\n\turl = https://example.invalid/vynamp-decode.git\n",
        )
        .unwrap();
        git_text(&root, &["add", ".gitmodules"]);
        let checkout = root.join("libs/decode");
        fs::create_dir_all(checkout.parent().unwrap()).unwrap();
        git_text(
            &source,
            &[
                "clone",
                "-q",
                "--no-hardlinks",
                source.to_str().unwrap(),
                checkout.to_str().unwrap(),
            ],
        );
        Self {
            temp,
            sha_one,
            sha_two,
        }
    }

    fn set_gitlink(&self, sha: &str) {
        git_text(
            self.temp.path(),
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{sha},libs/decode"),
            ],
        );
    }

    fn entry() -> xtask::validate::SubmoduleEntry {
        xtask::validate::SubmoduleEntry {
            name: "libs/decode".to_string(),
            url: "https://example.invalid/vynamp-decode.git".to_string(),
            path: Some("libs/decode".into()),
        }
    }
}

/// Submodule target verification is memoized per (checkout, gitlink): the second
/// call for the same pair returns the same verdict, and a moved gitlink occupies
/// a fresh cache slot instead of serving the stale verdict.
#[test]
fn submodule_target_cache_reuses_verdict_and_invalidates_on_gitlink_change() {
    let fixture = ModuleFixture::new();
    let root = fixture.temp.path().to_path_buf();
    // The checkout sits at sha_two (clone default), so pin the gitlink there to
    // get a verifiable pair; sha_one would report checkout_divergent before any
    // map could be built.
    fixture.set_gitlink(&fixture.sha_two);
    let entry = ModuleFixture::entry();
    let target = Path::new("tasks/ITEM.md");

    let mut cache = xtask::validate::SubmoduleTargetCache::new();
    assert!(cache.is_empty(), "fresh cache holds nothing");
    let first = xtask::validate::submodule_target_cached(&root, &entry, target, &mut cache);
    let second = xtask::validate::submodule_target_cached(&root, &entry, target, &mut cache);
    assert_eq!(
        first.debug_label(),
        second.debug_label(),
        "second call must be served from the cache"
    );
    assert_eq!(
        cache.len(),
        1,
        "one verified (checkout, gitlink) pair so far"
    );

    // Move the gitlink to the other commit, and move the checkout HEAD with it,
    // so the new pair is verifiable (a divergent pair is never cached) and must
    // occupy a fresh cache slot.
    fixture.set_gitlink(&fixture.sha_one);
    let checkout = root.join("libs/decode");
    git_text(&checkout, &["checkout", "-q", &fixture.sha_one]);
    let _third = xtask::validate::submodule_target_cached(&root, &entry, target, &mut cache);
    assert_eq!(cache.len(), 2, "a new gitlink must occupy a new cache slot");
}

/// A verified checkout yields a definitive verdict through the cached entry
/// point, so the memoization did not degrade the answer.
#[test]
fn submodule_target_cached_answers_definitively_on_verified_checkout() {
    let fixture = ModuleFixture::new();
    let root = fixture.temp.path().to_path_buf();
    let checkout = root.join("libs/decode");
    let sha = git_text(&checkout, &["rev-parse", "HEAD"]);
    fixture.set_gitlink(&sha);
    let status = xtask::validate::submodule_target_cached(
        &root,
        &ModuleFixture::entry(),
        Path::new("tasks/ITEM.md"),
        &mut xtask::validate::SubmoduleTargetCache::new(),
    );
    assert_eq!(
        status.debug_label(),
        "present",
        "verified checkout at the gitlink must give a definitive verdict"
    );
}

/// The cache key includes the target: two targets under the same (checkout,
/// gitlink) get their own verdicts, so an absent file is not served the verdict
/// of a present one.
#[test]
fn submodule_target_cache_distinguishes_targets_under_same_gitlink() {
    let fixture = ModuleFixture::new();
    let root = fixture.temp.path().to_path_buf();
    let checkout = root.join("libs/decode");
    let sha = git_text(&checkout, &["rev-parse", "HEAD"]);
    fixture.set_gitlink(&sha);
    let entry = ModuleFixture::entry();

    let mut cache = xtask::validate::SubmoduleTargetCache::new();
    let present = xtask::validate::submodule_target_cached(
        &root,
        &entry,
        Path::new("tasks/ITEM.md"),
        &mut cache,
    );
    let absent = xtask::validate::submodule_target_cached(
        &root,
        &entry,
        Path::new("tasks/NOPE.md"),
        &mut cache,
    );
    assert_eq!(present.debug_label(), "present");
    assert_eq!(
        absent.debug_label(),
        "missing",
        "an absent target must not inherit the present target's verdict"
    );
    // Cache is per (checkout, gitlink), not per target; both calls share the
    // same slot because they use the same gitlink.
    assert_eq!(cache.len(), 1, "single (checkout, gitlink) pair verified");
}

/// A target exactly equal to a nested gitlink path (mode 160000) inside the
/// submodule must come back inconclusive, not Present: the nested checkout was
/// never verified, so neither presence nor absence is proven.
#[test]
fn submodule_target_reports_nested_gitlink_target_as_inconclusive() {
    let fixture = ModuleFixture::new();
    let root = fixture.temp.path().to_path_buf();
    let checkout = root.join("libs/decode");
    // Commit the nested gitlink (a 160000 tree entry pointing at another repo)
    // inside the module source, then pin the umbrella gitlink at that commit.
    fs::write(checkout.join("tasks/ITEM.md"), "task\n").unwrap_or_else(|_| unreachable!());
    git_text(&checkout, &["init", "-q"]); // no-op if already a repo
    // Create a second repo to embed as a nested gitlink.
    let inner = fixture.temp.path().join("inner-source");
    fs::create_dir_all(&inner).unwrap();
    git_text(&inner, &["init", "-q"]);
    fs::write(inner.join("doc.md"), "nested\n").unwrap();
    git_text(&inner, &["add", "."]);
    git_text(&inner, &["commit", "-q", "-m", "inner"]);
    git_text(&inner, &["rev-parse", "HEAD"]);
    // Add the inner repo as a gitlink tree entry under vendor/nested.
    fs::create_dir_all(checkout.join("vendor/nested")).unwrap();
    let inner_sha = git_text(&inner, &["rev-parse", "HEAD"]);
    git_text(
        &checkout,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{inner_sha},vendor/nested"),
        ],
    );
    git_text(&checkout, &["commit", "-q", "-m", "with nested gitlink"]);
    let head = git_text(&checkout, &["rev-parse", "HEAD"]);
    fixture.set_gitlink(&head);
    let entry = ModuleFixture::entry();

    let status = xtask::validate::submodule_target_cached(
        &root,
        &entry,
        Path::new("vendor/nested"),
        &mut xtask::validate::SubmoduleTargetCache::new(),
    );
    assert_eq!(
        status.debug_label(),
        "inconclusive:checkout_partial",
        "a nested gitlink target must not be answered Present"
    );
}
