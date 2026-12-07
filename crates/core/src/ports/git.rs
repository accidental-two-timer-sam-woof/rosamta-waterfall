//! The git port used by initialization (SDS §4.16).

use std::fmt;

use super::HeldDir;
use super::repo_url::RepoUrl;

/// Clones a remote repository. Implemented by `rosamta-platform`.
pub trait GitClient {
    /// Clones `url` into `dest`, an empty directory that is being held
    /// (§4.10). Never reads standard input or prompts the user.
    fn clone_into(&self, url: &RepoUrl, dest: &dyn HeldDir) -> Result<(), GitError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitError {
    /// No `git` executable was found.
    NotFound,
    /// git's exit status and its filtered, truncated standard error.
    Failed { status: Option<i32>, stderr: String },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("git executable not found"),
            Self::Failed { status, stderr } => match status {
                Some(code) => write!(f, "git exited with status {code}: {stderr}"),
                None => write!(f, "git was terminated: {stderr}"),
            },
        }
    }
}

impl std::error::Error for GitError {}
