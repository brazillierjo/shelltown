//! Project detection from `.git` files only. No `git` is run (F28).
use shelltown_core::gitdetect::{detect_project, ProjectKind};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!(
            "shelltown-git-{}-{}-{}",
            name,
            std::process::id(),
            nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Tmp(fs::canonicalize(dir).unwrap())
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Repository with a worktree, written by hand as `git worktree add` would.
fn repo_with_worktree(t: &Tmp) -> (PathBuf, PathBuf) {
    let repo = t.path("atlas");
    write(&repo.join(".git/HEAD"), "ref: refs/heads/main\n");
    let wt = t.path("arbres/cache");
    fs::create_dir_all(&wt).unwrap();
    let admin = repo.join(".git/worktrees/cache");
    write(&admin.join("HEAD"), "ref: refs/heads/refonte-cache\n");
    write(&admin.join("commondir"), "../..\n");
    write(
        &admin.join("gitdir"),
        &format!("{}\n", wt.join(".git").display()),
    );
    write(&wt.join(".git"), &format!("gitdir: {}\n", admin.display()));
    (repo, wt)
}

#[test]
fn plain_repository_gives_root_name_branch_and_relative_workdir() {
    let t = Tmp::new("simple");
    let repo = t.path("atlas");
    write(&repo.join(".git/HEAD"), "ref: refs/heads/feature/x\n");
    fs::create_dir_all(repo.join("moteur/src")).unwrap();
    let found = detect_project(&repo.join("moteur/src")).unwrap();
    assert_eq!(found.kind, ProjectKind::Git);
    assert_eq!(found.root, repo);
    assert_eq!(found.name, "atlas");
    assert_eq!(found.branch.as_deref(), Some("feature/x"));
    assert_eq!(found.worktree, None);
    assert_eq!(found.workdir.as_deref(), Some("moteur/src"));
    assert!(
        found.hint.as_deref().unwrap().starts_with('…'),
        "no absolute path in the index"
    );
    assert!(found.hint.as_deref().unwrap().ends_with("/atlas"));
}

#[test]
fn worktrees_of_one_repository_share_the_same_root() {
    let t = Tmp::new("worktree");
    let (repo, wt) = repo_with_worktree(&t);
    let main = detect_project(&repo).unwrap();
    let tree = detect_project(&wt).unwrap();
    assert_eq!(main.root, tree.root, "same repository, same room");
    assert_eq!(tree.worktree.as_deref(), Some("cache"));
    assert_eq!(tree.branch.as_deref(), Some("refonte-cache"));
    assert_eq!(main.branch.as_deref(), Some("main"));
    assert_eq!(main.worktree, None);
    // The current directory stays relative to the worktree: no absolute path leaks out.
    assert_eq!(tree.workdir, None);
}

#[test]
fn detached_head_has_no_branch() {
    let t = Tmp::new("detache");
    let repo = t.path("r");
    write(
        &repo.join(".git/HEAD"),
        "3f2a9c1b7e4d5f6a8b9c0d1e2f3a4b5c6d7e8f90\n",
    );
    assert_eq!(detect_project(&repo).unwrap().branch, None);
}

#[test]
fn folder_without_git_is_its_own_folder_project() {
    let t = Tmp::new("dossier");
    let dir = t.path("notes");
    fs::create_dir_all(&dir).unwrap();
    let found = detect_project(&dir).unwrap();
    assert_eq!(found.kind, ProjectKind::Folder);
    assert_eq!(found.root, dir);
    assert_eq!(found.branch, None);
}

#[test]
fn sec_repo_reader_no_follow() {
    let t = Tmp::new("lien");
    let outside = t.path("ailleurs");
    write(&outside.join("HEAD"), "ref: refs/heads/volee\n");
    let repo = t.path("r");
    fs::create_dir_all(&repo).unwrap();
    symlink(&outside, repo.join(".git")).unwrap();
    let found = detect_project(&repo).unwrap();
    assert_eq!(
        found.kind,
        ProjectKind::Folder,
        "a linked .git is not followed"
    );
    assert_eq!(found.branch, None);

    // HEAD linked to another file: no branch read.
    let t2 = Tmp::new("lien2");
    let repo2 = t2.path("r");
    fs::create_dir_all(repo2.join(".git")).unwrap();
    write(&t2.path("secret"), "ref: refs/heads/secret\n");
    symlink(t2.path("secret"), repo2.join(".git/HEAD")).unwrap();
    assert_eq!(detect_project(&repo2).unwrap().branch, None);
}

#[test]
fn sec_repo_reader_gitdir_traversal() {
    // A hostile folder claims to belong to another repository: without a back link, it stays on its own.
    let t = Tmp::new("traverse");
    let (repo, _wt) = repo_with_worktree(&t);
    let hostile = t.path("hostile");
    write(
        &hostile.join(".git"),
        &format!("gitdir: {}\n", repo.join(".git/worktrees/cache").display()),
    );
    let found = detect_project(&hostile).unwrap();
    assert_ne!(found.root, repo, "hijacking another repository's room");
    assert_eq!(found.root, hostile);

    // gitdir that climbs anywhere.
    let h2 = t.path("hostile2");
    write(&h2.join(".git"), "gitdir: ../../../../../../etc\n");
    let f2 = detect_project(&h2).unwrap();
    assert_eq!(f2.root, h2);
    assert_eq!(f2.branch, None);

    // Huge .git file, FIFO: nothing blocks and nothing blows up.
    let h3 = t.path("hostile3");
    fs::create_dir_all(&h3).unwrap();
    fs::write(h3.join(".git"), vec![b'x'; 2 * 1024 * 1024]).unwrap();
    assert_eq!(detect_project(&h3).unwrap().root, h3);
    let h4 = t.path("hostile4");
    fs::create_dir_all(&h4).unwrap();
    let fifo = std::ffi::CString::new(h4.join(".git").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert_eq!(detect_project(&h4).unwrap().root, h4);
}

#[test]
fn branch_name_is_neutralized() {
    let t = Tmp::new("branche");
    let repo = t.path("r");
    write(
        &repo.join(".git/HEAD"),
        "ref: refs/heads/bad\u{1b}[2Jname\n",
    );
    let branch = detect_project(&repo).unwrap().branch.unwrap();
    assert!(!branch.contains('\u{1b}'));
}

#[test]
fn hostile_or_missing_cwd_gives_nothing_instead_of_failing() {
    assert!(detect_project(Path::new("relatif/chemin")).is_none());
    assert!(
        detect_project(Path::new("/path/that/does/not/exist/at/all"))
            .is_some_and(|p| p.kind == ProjectKind::Folder)
    );
    assert!(detect_project(Path::new("")).is_none());
    assert!(
        detect_project(Path::new("/a/../../etc")).is_none(),
        "the .. are not interpreted"
    );
}

#[test]
fn real_git_worktree_is_recognized_from_its_files_alone() {
    // `git` is only used here to build the test repository, in a folder of ours: the detection reads the files.
    let root = std::fs::canonicalize(std::env::temp_dir())
        .unwrap()
        .join(format!(
            "mt-gitreel-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    let repo = root.join("depot");
    let tree = root.join("arbres").join("essai");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = std::process::Command::new("/usr/bin/git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            // Run from a git hook (pre-push in a linked worktree), git exports these: they would point the test at our repository.
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_PREFIX")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&repo, &["init", "-q", "-b", "principale"]);
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-q", "-m", "start"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "branche-essai",
            tree.to_str().unwrap(),
        ],
    );
    std::fs::create_dir_all(tree.join("sous/dossier")).unwrap();

    let main = detect_project(&repo).expect("repository");
    assert_eq!(main.kind, ProjectKind::Git);
    assert_eq!(main.name, "depot");
    assert_eq!(main.branch.as_deref(), Some("principale"));
    assert_eq!(main.worktree, None);

    let other = detect_project(&tree.join("sous/dossier")).expect("worktree");
    assert_eq!(other.kind, ProjectKind::Git);
    assert_eq!(other.root, main.root, "same repository, same room");
    assert_eq!(other.name, "depot");
    assert_eq!(other.branch.as_deref(), Some("branche-essai"));
    assert_eq!(other.worktree.as_deref(), Some("essai"));
    assert_eq!(other.workdir.as_deref(), Some("sous/dossier"));
    std::fs::remove_dir_all(&root).unwrap();
}
