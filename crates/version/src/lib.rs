//! The version a Herald build reports, worked out in a build script.
//!
//! A release reports its version as it is (`0.2.0`). Any other build reports
//! a pre-release of it with the commit as build metadata
//! (`0.2.0-dev+g1a2b3c4`, `.dirty` with uncommitted changes), or just
//! `0.2.0-dev` when there is no git to ask. A build is the release when
//! `HERALD_VERSION` says so (CI does for release builds) or when it is a
//! clean checkout of the tag `v<version>`.
//!
//! ```text
//! // build.rs
//! fn main() {
//!     version::emit(env!("CARGO_PKG_VERSION"));
//! }
//! // in the crate
//! pub const VERSION: &str = env!("HERALD_BUILD_VERSION");
//! ```

use std::{path::Path, process::Command};

/// Sets the version outright, e.g. `HERALD_VERSION=0.2.0` for a release.
pub const OVERRIDE: &str = "HERALD_VERSION";

/// The variable the crate reads the version from with `env!`.
pub const OUTPUT: &str = "HERALD_BUILD_VERSION";

/// Works out the version of a package at `package` (its `Cargo.toml`
/// version), passes it to the compiler as [`OUTPUT`] and tells cargo when to
/// work it out again. Call from a build script.
pub fn emit(package: &str) {
    println!("cargo::rerun-if-env-changed={OVERRIDE}");
    let given = std::env::var(OVERRIDE).ok();
    let tag = format!("v{package}");
    let described = git(&[
        "describe",
        "--tags",
        "--long",
        "--always",
        "--abbrev=7",
        "--match",
        &tag,
    ]);
    // Not `describe --dirty`: that rewrites the index, which is watched.
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
        .is_some_and(|changes| !changes.trim().is_empty());
    let version = version(package, given.as_deref(), described.as_deref(), dirty);
    watch();
    println!("cargo::rustc-env={OUTPUT}={version}");
}

/// The version to report for a package at `package`.
///
/// `given` (from [`OVERRIDE`]) wins unless it is empty. Otherwise
/// `describe` is what `git describe --tags --long --always --match
/// v<package>` printed (`None` without git) and `dirty` whether tracked
/// files have uncommitted changes: only a clean checkout of the tag is the
/// release, anything else a pre-release of it.
#[must_use]
pub fn version(package: &str, given: Option<&str>, describe: Option<&str>, dirty: bool) -> String {
    if let Some(given) = given.map(str::trim).filter(|g| !g.is_empty()) {
        return given.to_owned();
    }
    match describe.and_then(|d| parse(package, d.trim())) {
        Some((true, _)) if !dirty => package.to_owned(),
        Some((_, commit)) => {
            let dirty = if dirty { ".dirty" } else { "" };
            format!("{package}-dev+g{commit}{dirty}")
        }
        None => format!("{package}-dev"),
    }
}

/// Reads `v0.2.0-3-g1a2b3c4` (3 commits after the tag) or, when the tag is
/// not in the history, `1a2b3c4`: whether this is the commit tagged
/// `v<package>`, and the abbreviated commit hash.
fn parse<'a>(package: &str, describe: &'a str) -> Option<(bool, &'a str)> {
    let (release, commit) = match describe.rsplit_once('-') {
        Some((head, commit)) => {
            let (tag, after) = head.rsplit_once('-')?;
            let release = after == "0" && tag.strip_prefix('v') == Some(package);
            (release, commit.strip_prefix('g')?)
        }
        None => (false, describe),
    };
    let hex = !commit.is_empty() && commit.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then_some((release, commit))
}

/// Tells cargo to run the build script again when git's answer may change:
/// a commit or another branch (`HEAD`, the branch, packed refs), a new tag,
/// staging (the index), or an edit to any tracked file (so `.dirty` is not
/// missed, and a build from the release tag stops being the release).
fn watch() {
    let branch = git(&["symbolic-ref", "-q", "HEAD"]);
    let mut args = vec!["rev-parse"];
    for path in ["HEAD", "index", "packed-refs", "refs/tags"]
        .into_iter()
        .chain(branch.as_deref().map(str::trim))
    {
        args.extend(["--git-path", path]);
    }
    let refs = git(&args).unwrap_or_default();
    let files = git(&["ls-files", "-z", ":/"]).unwrap_or_default();
    // Paths are relative to the package, as cargo expects. A path that does
    // not exist (a deleted file) would make cargo run the script every time.
    for path in refs.lines().chain(files.split('\0')) {
        if !path.is_empty() && !path.contains('\n') && Path::new(path).exists() {
            println!("cargo::rerun-if-changed={path}");
        }
    }
}

/// Runs git in the package's directory, without writing to the repository
/// (no index refresh); `None` if git is missing, this is not a repository,
/// or the command fails.
fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn a_clean_checkout_of_the_release_tag_is_the_release() {
        assert_eq!(
            version("0.2.0", None, Some("v0.2.0-0-g1a2b3c4\n"), false),
            "0.2.0"
        );
    }

    #[test]
    fn commits_after_the_tag_are_a_dev_build_of_that_commit() {
        assert_eq!(
            version("0.2.0", None, Some("v0.2.0-3-g1a2b3c4"), false),
            "0.2.0-dev+g1a2b3c4"
        );
    }

    #[test]
    fn uncommitted_changes_make_a_dirty_dev_build() {
        assert_eq!(
            version("0.2.0", None, Some("v0.2.0-0-g1a2b3c4"), true),
            "0.2.0-dev+g1a2b3c4.dirty",
            "even on the release tag"
        );
        assert_eq!(
            version("0.2.0", None, Some("v0.2.0-3-g1a2b3c4"), true),
            "0.2.0-dev+g1a2b3c4.dirty"
        );
    }

    #[test]
    fn without_the_tag_the_commit_still_shows() {
        // A shallow clone without tags, or a version not tagged yet.
        assert_eq!(
            version("0.2.0", None, Some("1a2b3c4"), false),
            "0.2.0-dev+g1a2b3c4"
        );
        assert_eq!(
            version("0.2.0", None, Some("1a2b3c4"), true),
            "0.2.0-dev+g1a2b3c4.dirty"
        );
        assert_eq!(
            version("0.2.0", None, Some("v0.1.0-0-g1a2b3c4"), false),
            "0.2.0-dev+g1a2b3c4",
            "another version's tag is not this release"
        );
    }

    #[test]
    fn a_pre_release_version_works_the_same() {
        assert_eq!(
            version("0.3.0-rc.1", None, Some("v0.3.0-rc.1-0-g1a2b3c4"), false),
            "0.3.0-rc.1"
        );
        assert_eq!(
            version("0.3.0-rc.1", None, Some("v0.3.0-rc.1-2-g1a2b3c4"), false),
            "0.3.0-rc.1-dev+g1a2b3c4"
        );
    }

    #[test]
    fn without_git_it_is_a_dev_build() {
        assert_eq!(version("0.2.0", None, None, false), "0.2.0-dev");
        assert_eq!(
            version("0.2.0", None, Some(""), false),
            "0.2.0-dev",
            "unreadable output"
        );
        assert_eq!(
            version("0.2.0", None, Some("v0.2.0-0-1a2b3c4"), false),
            "0.2.0-dev",
            "unreadable output"
        );
    }

    #[test]
    fn a_given_version_wins() {
        assert_eq!(
            version("0.2.0", Some("0.2.0"), Some("v0.2.0-3-g1a2b3c4"), true),
            "0.2.0"
        );
        assert_eq!(version("0.2.0", Some(" 0.2.0\n"), None, false), "0.2.0");
        assert_eq!(
            version("0.2.0", Some(""), Some("v0.2.0-3-g1a2b3c4"), false),
            "0.2.0-dev+g1a2b3c4",
            "an empty one counts as not set"
        );
    }
}
