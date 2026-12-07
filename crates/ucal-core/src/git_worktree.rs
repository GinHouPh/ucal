use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionWorktree {
    pub path: String,
    pub branch: String,
    #[serde(default)]
    pub project_subdirectory: Option<String>,
    #[serde(default)]
    pub removed: bool,
}

pub fn worktree_add_args(repo: &Path, branch: &str, path: &Path) -> Vec<OsString> {
    vec![
        OsString::from("-C"),
        repo.as_os_str().to_os_string(),
        OsString::from("worktree"),
        OsString::from("add"),
        OsString::from("-b"),
        OsString::from(branch),
        path.as_os_str().to_os_string(),
        OsString::from("HEAD"),
    ]
}

pub fn session_worktree_path(root: &Path, session_key: &str) -> Result<PathBuf> {
    if session_key.is_empty()
        || !session_key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        anyhow::bail!("session worktree key must contain only ASCII letters, digits, or hyphens");
    }
    Ok(root.join(format!("session-{session_key}")))
}

pub fn create_session_worktree(
    project_dir: &str,
    worktree_root: &Path,
    session_key: &str,
) -> Result<SessionWorktree> {
    let project = git_compatible_path(
        Path::new(project_dir)
            .canonicalize()
            .with_context(|| format!("failed to resolve project directory: {project_dir}"))?,
    );
    if !project.is_dir() {
        anyhow::bail!("project path is not a directory: {}", project.display());
    }
    let repository_root = git_repository_root(&project)?;
    let project_subdirectory = project
        .strip_prefix(&repository_root)
        .context("selected project directory is not inside the Git repository root")?;
    let project_subdirectory = (!project_subdirectory.as_os_str().is_empty())
        .then(|| project_subdirectory.to_string_lossy().into_owned());

    std::fs::create_dir_all(worktree_root).with_context(|| {
        format!(
            "failed to create worktree directory: {}",
            worktree_root.display()
        )
    })?;
    let worktree_root = git_compatible_path(worktree_root.canonicalize().with_context(|| {
        format!(
            "failed to resolve worktree directory: {}",
            worktree_root.display()
        )
    })?);
    let path = session_worktree_path(&worktree_root, session_key)?;
    if path.exists() {
        anyhow::bail!("session worktree path already exists: {}", path.display());
    }
    let branch = format!("ucal/session/{session_key}");
    let args = worktree_add_args(&repository_root, &branch, &path);
    let output = Command::new("git")
        .args(&args)
        .output()
        .context("failed to start git while creating a session worktree")?;
    if !output.status.success() {
        anyhow::bail!(
            "git worktree creation failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    Ok(SessionWorktree {
        path: path.to_string_lossy().into_owned(),
        branch,
        project_subdirectory,
        removed: false,
    })
}

pub fn validate_session_worktree(worktree: &SessionWorktree) -> Result<()> {
    if worktree.removed {
        anyhow::bail!(
            "saved worktree was explicitly removed; refusing to fall back to the shared project"
        );
    }
    // Checklist SEC-11: a tampered row must not walk out of the worktree
    // with a relative path.
    if let Some(subdirectory) = &worktree.project_subdirectory {
        let hostile = Path::new(subdirectory).components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::RootDir
            )
        });
        if hostile {
            anyhow::bail!("session worktree subdirectory escapes the worktree: {subdirectory}");
        }
    }
    let path = Path::new(&worktree.path);
    if !path.is_dir() {
        anyhow::bail!(
            "saved session worktree is missing: {}; refusing to fall back to the shared project",
            path.display()
        );
    }
    let repository_root = git_repository_root(path)?;
    let worktree_root = git_compatible_path(
        path.canonicalize()
            .with_context(|| format!("failed to resolve saved worktree: {}", path.display()))?,
    );
    if repository_root != worktree_root {
        anyhow::bail!(
            "saved session path is not the root of its Git worktree: {}",
            path.display()
        );
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["branch", "--show-current"])
        .output()
        .context("failed to start git while validating the saved worktree")?;
    if !output.status.success() {
        anyhow::bail!(
            "failed to inspect saved worktree branch: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let actual_branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if actual_branch != worktree.branch {
        anyhow::bail!(
            "saved worktree branch mismatch: expected '{}', found '{}'",
            worktree.branch,
            actual_branch
        );
    }
    if let Some(subdirectory) = &worktree.project_subdirectory {
        let relative = Path::new(subdirectory);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            anyhow::bail!("saved worktree project path is not a safe relative directory");
        }
        if !path.join(relative).is_dir() {
            anyhow::bail!(
                "selected project directory is missing inside saved worktree: {}",
                path.join(relative).display()
            );
        }
    }
    Ok(())
}

pub fn remove_managed_worktree(
    project_dir: &str,
    managed_root: &Path,
    worktree: &SessionWorktree,
) -> Result<()> {
    let (managed_path, session_key) = validate_managed_identity(managed_root, worktree)?;
    validate_session_worktree(worktree)?;
    let expected_branch = format!("refs/heads/{}", worktree.branch);
    if !is_registered_worktree(project_dir, &managed_path, &expected_branch)? {
        anyhow::bail!(
            "worktree is not registered under the expected project and branch; refusing removal"
        );
    }

    let status = Command::new("git")
        .arg("-C")
        .arg(&managed_path)
        .args([
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignored=traditional",
        ])
        .output()
        .context("failed to start git while checking worktree changes")?;
    if !status.status.success() {
        anyhow::bail!(
            "failed to inspect worktree changes: {}",
            String::from_utf8_lossy(&status.stderr).trim()
        );
    }
    if !status.stdout.is_empty() {
        anyhow::bail!(
            "worktree contains tracked, staged, untracked, or ignored data; refusing cleanup"
        );
    }

    let output = Command::new("git")
        .arg("-C")
        .arg(project_dir)
        .args(["worktree", "remove", "--"])
        .arg(&managed_path)
        .output()
        .context("failed to start git while removing the worktree")?;
    if !output.status.success() {
        anyhow::bail!(
            "git refused to remove worktree '{}': {}",
            session_key,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn validate_managed_identity(
    managed_root: &Path,
    worktree: &SessionWorktree,
) -> Result<(PathBuf, String)> {
    let root = git_compatible_path(
        managed_root
            .canonicalize()
            .context("UCAL-managed worktree directory is unavailable")?,
    );
    let path = git_compatible_path(
        Path::new(&worktree.path)
            .canonicalize()
            .context("saved worktree path is unavailable")?,
    );
    if path.parent() != Some(root.as_path()) {
        anyhow::bail!("saved worktree is outside UCAL's managed worktree directory");
    }
    let directory_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("saved worktree path has no valid directory name")?;
    let session_key = directory_name
        .strip_prefix("session-")
        .filter(|key| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        .context("saved worktree path does not match UCAL's session naming")?
        .to_string();
    if worktree.branch != format!("ucal/session/{session_key}") {
        anyhow::bail!("saved worktree branch does not match its UCAL session path");
    }
    Ok((path, session_key))
}

fn is_registered_worktree(
    project_dir: &str,
    expected_path: &Path,
    expected_branch: &str,
) -> Result<bool> {
    let output = Command::new("git")
        .arg("-C")
        .arg(project_dir)
        .args(["worktree", "list", "--porcelain", "-z"])
        .output()
        .context("failed to start git while verifying worktree registration")?;
    if !output.status.success() {
        anyhow::bail!(
            "failed to list project worktrees: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut entry_path: Option<PathBuf> = None;
    let mut entry_branch: Option<String> = None;
    for field in output.stdout.split(|byte| *byte == 0) {
        if field.is_empty() {
            if registered_entry_matches(
                entry_path.as_deref(),
                entry_branch.as_deref(),
                expected_path,
                expected_branch,
            ) {
                return Ok(true);
            }
            entry_path = None;
            entry_branch = None;
            continue;
        }
        let field = String::from_utf8_lossy(field);
        if let Some(path) = field.strip_prefix("worktree ") {
            entry_path = Some(PathBuf::from(path));
        } else if let Some(branch) = field.strip_prefix("branch ") {
            entry_branch = Some(branch.to_string());
        }
    }
    Ok(registered_entry_matches(
        entry_path.as_deref(),
        entry_branch.as_deref(),
        expected_path,
        expected_branch,
    ))
}

fn registered_entry_matches(
    listed_path: Option<&Path>,
    listed_branch: Option<&str>,
    expected_path: &Path,
    expected_branch: &str,
) -> bool {
    listed_path
        .and_then(|path| path.canonicalize().ok())
        .map(git_compatible_path)
        .as_deref()
        == Some(expected_path)
        && listed_branch == Some(expected_branch)
}

fn git_repository_root(path: &Path) -> Result<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .with_context(|| format!("failed to start git while validating {}", path.display()))?;
    if !output.status.success() {
        anyhow::bail!(
            "selected project is not inside a Git repository: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    PathBuf::from(root)
        .canonicalize()
        .map(git_compatible_path)
        .context("Git returned an invalid repository root path")
}

#[cfg(windows)]
fn git_compatible_path(path: PathBuf) -> PathBuf {
    let value = path.to_string_lossy();
    if let Some(unc_path) = value.strip_prefix("\\\\?\\UNC\\") {
        return PathBuf::from(format!("\\\\{unc_path}"));
    }
    if let Some(path) = value.strip_prefix("\\\\?\\") {
        return PathBuf::from(path);
    }
    path
}

#[cfg(not(windows))]
fn git_compatible_path(path: PathBuf) -> PathBuf {
    path
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "tests may unwrap; the lint guards the lib, not tests"
)]
#[allow(clippy::expect_used, reason = "tests may expect")]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("ucal-worktree-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn git(path: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn init_test_repo(root: &Path) -> PathBuf {
        let repo = root.join("project");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init"]);
        git(
            &repo,
            &["config", "user.email", "ucal-test@example.invalid"],
        );
        git(&repo, &["config", "user.name", "UCAL test"]);
        std::fs::write(repo.join("tracked.txt"), "baseline\n").unwrap();
        std::fs::write(repo.join(".gitignore"), "ignored.txt\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "initial"]);
        repo
    }

    fn create_test_worktree(
        root: &Path,
        repo: &Path,
        session_key: &str,
    ) -> (PathBuf, SessionWorktree) {
        let managed_root = root.join("app data").join("worktrees");
        let worktree =
            create_session_worktree(repo.to_str().unwrap(), &managed_root, session_key).unwrap();
        (managed_root, worktree)
    }

    fn branch_exists(repo: &Path, branch: &str) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["show-ref", "--verify", "--quiet"])
            .arg(format!("refs/heads/{branch}"))
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn worktree_argv_keeps_paths_with_spaces_as_single_arguments() {
        let repo = Path::new("C:\\Users\\Test User\\source repo");
        let path = Path::new("C:\\Users\\Test User\\ucal worktrees\\session-a1");
        let args = worktree_add_args(repo, "ucal/session/a1", path);
        let args = args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            [
                "-C",
                "C:\\Users\\Test User\\source repo",
                "worktree",
                "add",
                "-b",
                "ucal/session/a1",
                "C:\\Users\\Test User\\ucal worktrees\\session-a1",
                "HEAD",
            ]
        );
        assert_eq!(
            session_worktree_path(Path::new("worktrees root"), "a1-b2").unwrap(),
            PathBuf::from("worktrees root").join("session-a1-b2")
        );
        assert!(session_worktree_path(Path::new("worktrees root"), "../shared").is_err());
    }

    #[test]
    fn create_session_worktree_validates_git_repository_and_keeps_project_subdirectory() {
        let root = temp_dir("repo-validation");
        let repo = root.join("repository with spaces");
        std::fs::create_dir_all(repo.join("nested project")).unwrap();
        git(&repo, &["init"]);
        git(
            &repo,
            &["config", "user.email", "ucal-test@example.invalid"],
        );
        git(&repo, &["config", "user.name", "UCAL test"]);
        std::fs::write(repo.join("nested project").join("README"), "test").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "initial"]);

        let worktrees = root.join("app data").join("worktrees");
        let worktree = create_session_worktree(
            repo.join("nested project").to_str().unwrap(),
            &worktrees,
            "session-a1",
        )
        .unwrap();
        assert_eq!(worktree.branch, "ucal/session/session-a1");
        assert_eq!(
            worktree.project_subdirectory.as_deref(),
            Some("nested project")
        );
        assert!(Path::new(&worktree.path).join("nested project").is_dir());
        validate_session_worktree(&worktree).unwrap();

        let project_path = repo.join("nested project");
        let mut metadata = crate::SessionMetadata {
            project_dir: project_path.to_string_lossy().into_owned(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: None,
        };
        assert!(
            crate::prepare_session_worktree(&mut metadata, true, &worktrees, "session-a1").is_err()
        );
        assert!(metadata.worktree.is_none());
        assert_eq!(metadata.working_directory(), project_path);
        crate::remove_test_root(&root);
    }

    #[test]
    fn failed_worktree_setup_returns_error_instead_of_a_shared_directory_fallback() {
        let root = temp_dir("not-a-repo");
        let worktree_root = root.join("worktrees");
        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let result =
            create_session_worktree(project.to_str().unwrap(), &worktree_root, "session-a2");
        assert!(result.is_err());
        assert!(!worktree_root.join("session-session-a2").exists());
        crate::remove_test_root(&root);
    }

    #[test]
    fn missing_saved_worktree_is_an_error_not_a_fallback() {
        let root = temp_dir("missing-worktree");
        let worktree = SessionWorktree {
            path: root.join("removed").to_string_lossy().into_owned(),
            branch: "ucal/session/session-a3".into(),
            project_subdirectory: None,
            removed: false,
        };
        let error = validate_session_worktree(&worktree).unwrap_err();
        assert!(error.to_string().contains("refusing to fall back"));
        crate::remove_test_root(&root);
    }

    #[test]
    fn clean_cleanup_updates_session_state_and_retains_the_branch() {
        let root = temp_dir("clean-cleanup");
        let repo = init_test_repo(&root);
        let (managed_root, worktree) = create_test_worktree(&root, &repo, "clean");
        let metadata = crate::SessionMetadata {
            project_dir: repo.to_string_lossy().into_owned(),
            command: "agent".into(),
            args: Vec::new(),
            worktree: Some(worktree.clone()),
        };
        let mut store = crate::SqliteStore::open(":memory:").unwrap();
        let session_id = store
            .insert_session(&metadata, crate::PersistedSessionStatus::Running, 24, 80)
            .unwrap();
        assert!(store
            .cleanup_session_worktree(session_id, &managed_root)
            .is_err());
        assert!(Path::new(&worktree.path).is_dir());
        store
            .update_status(session_id, crate::PersistedSessionStatus::Exited)
            .unwrap();

        store
            .cleanup_session_worktree(session_id, &managed_root)
            .unwrap();
        assert!(!Path::new(&worktree.path).exists());
        assert!(branch_exists(&repo, &worktree.branch));
        let saved = store.list_sessions().unwrap().remove(0);
        let removed = saved.metadata.worktree.unwrap();
        assert!(removed.removed);
        assert!(crate::prepare_session_worktree(
            &mut crate::SessionMetadata {
                worktree: Some(removed),
                ..metadata
            },
            true,
            &managed_root,
            "replacement"
        )
        .is_err());
        drop(store);
        crate::remove_test_root(&root);
    }

    #[test]
    fn cleanup_refuses_tracked_staged_untracked_and_ignored_data() {
        let root = temp_dir("dirty-cleanup");
        let repo = init_test_repo(&root);

        let (managed_root, staged_worktree) = create_test_worktree(&root, &repo, "staged-dirty");
        std::fs::write(
            Path::new(&staged_worktree.path).join("tracked.txt"),
            "edited\n",
        )
        .unwrap();
        git(Path::new(&staged_worktree.path), &["add", "tracked.txt"]);
        let error =
            remove_managed_worktree(repo.to_str().unwrap(), &managed_root, &staged_worktree)
                .unwrap_err();
        assert!(error.to_string().contains("refusing cleanup"));
        assert!(Path::new(&staged_worktree.path).is_dir());

        let (managed_root, untracked_worktree) =
            create_test_worktree(&root, &repo, "untracked-dirty");
        std::fs::write(
            Path::new(&untracked_worktree.path).join("user-data.txt"),
            "keep me\n",
        )
        .unwrap();
        assert!(remove_managed_worktree(
            repo.to_str().unwrap(),
            &managed_root,
            &untracked_worktree
        )
        .is_err());
        assert!(Path::new(&untracked_worktree.path)
            .join("user-data.txt")
            .exists());

        let (managed_root, ignored_worktree) = create_test_worktree(&root, &repo, "ignored-data");
        std::fs::write(
            Path::new(&ignored_worktree.path).join("ignored.txt"),
            "possibly user data\n",
        )
        .unwrap();
        assert!(
            remove_managed_worktree(repo.to_str().unwrap(), &managed_root, &ignored_worktree)
                .is_err()
        );
        assert!(Path::new(&ignored_worktree.path)
            .join("ignored.txt")
            .exists());
        crate::remove_test_root(&root);
    }

    #[test]
    fn cleanup_refuses_paths_or_branches_that_do_not_match_the_session() {
        let root = temp_dir("identity-mismatch");
        let repo = init_test_repo(&root);
        let (managed_root, worktree) = create_test_worktree(&root, &repo, "identity");

        let outside_path = root.join("outside-worktree");
        std::fs::create_dir_all(&outside_path).unwrap();
        let mut path_mismatch = worktree.clone();
        path_mismatch.path = outside_path.to_string_lossy().into_owned();
        assert!(
            remove_managed_worktree(repo.to_str().unwrap(), &managed_root, &path_mismatch).is_err()
        );

        let mut branch_mismatch = worktree.clone();
        branch_mismatch.branch = "ucal/session/other".into();
        assert!(
            remove_managed_worktree(repo.to_str().unwrap(), &managed_root, &branch_mismatch)
                .is_err()
        );
        assert!(Path::new(&worktree.path).is_dir());
        assert!(branch_exists(&repo, &worktree.branch));
        crate::remove_test_root(&root);
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "tests may unwrap; the lint guards the lib, not tests"
)]
#[allow(clippy::expect_used, reason = "tests may expect")]
mod confinement_tests {
    use super::*;

    #[test]
    fn worktree_naming_rejects_traversal_and_absolute_keys() {
        // Checklist SEC-11: `..`, absolute paths and separators cannot leave
        // the worktree root through the session key.
        let root = Path::new("/tmp/ucal-worktrees");
        for hostile in [
            "",
            "..",
            "../escape",
            "a/../b",
            "/absolute",
            "a/b",
            r"a\b",
            ".",
            "hidden.",
        ] {
            assert!(
                session_worktree_path(root, hostile).is_err(),
                "the hostile key {hostile:?} was accepted"
            );
        }
        // A clean key stays inside the root, prefixed and flattened.
        let path = session_worktree_path(root, "abc-123").unwrap();
        assert_eq!(path, PathBuf::from("/tmp/ucal-worktrees/session-abc-123"));
    }

    #[test]
    fn a_saved_worktree_row_cannot_walk_out_with_a_relative_subdirectory() {
        // Checklist SEC-11: project_subdirectory from a tampered store row
        // is refused when it contains `..` or is absolute.
        let hostile = SessionWorktree {
            path: std::env::temp_dir().to_string_lossy().to_string(),
            branch: "ucal/session/x".into(),
            project_subdirectory: Some("../..".into()),
            removed: false,
        };
        let error =
            validate_session_worktree(&hostile).expect_err("a `..` subdirectory is refused");
        assert!(
            error.to_string().contains("escapes the worktree"),
            "{error}"
        );
        let absolute = SessionWorktree {
            path: std::env::temp_dir().to_string_lossy().to_string(),
            branch: "ucal/session/x".into(),
            project_subdirectory: Some("/etc".into()),
            removed: false,
        };
        let error =
            validate_session_worktree(&absolute).expect_err("an absolute subdirectory is refused");
        assert!(
            error.to_string().contains("escapes the worktree"),
            "{error}"
        );
        // A clean subdirectory passes the confinement check (the later git
        // checks refuse a directory that is not a real worktree).
        let clean = SessionWorktree {
            path: std::env::temp_dir().to_string_lossy().to_string(),
            branch: "ucal/session/x".into(),
            project_subdirectory: Some("src".into()),
            removed: false,
        };
        #[allow(
            clippy::expect_used,
            reason = "asserting the refusal kind, not panicking"
        )]
        let error = validate_session_worktree(&clean)
            .expect_err("a non-worktree directory is still refused by the git checks");
        assert!(
            !error.to_string().contains("escapes the worktree"),
            "the clean subdirectory is not the refusal: {error}"
        );
    }
}
