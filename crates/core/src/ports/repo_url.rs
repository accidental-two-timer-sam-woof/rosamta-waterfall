//! Validated remote repository URLs (SDS C8, IF-012).

use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoUrlError {
    Empty,
    ControlOrWhitespace,
    UnsupportedScheme,
    CredentialsInUrl,
    InvalidHost,
    InvalidPort,
    InvalidPath,
}

/// A remote repository URL that is safe to pass to `git clone`.
///
/// Only three forms are accepted:
///
/// - `https://host[:port]/path`, with no userinfo, `?`, or `#`, so no
///   secret can reach the command line or `.git/config`.
/// - `ssh://[user@]host[:port]/path`
/// - SCP style `user@host:path`
///
/// An SSH username must not contain `:`, `/`, or `%2f`, and neither the
/// username nor the host may start with `-`. An SCP host must not contain
/// `/`, which git would read as a local path. A port must be in `1..=65535`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoUrl(String);

impl RepoUrl {
    pub fn parse(raw: &str) -> Result<Self, RepoUrlError> {
        if raw.is_empty() {
            return Err(RepoUrlError::Empty);
        }
        if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(RepoUrlError::ControlOrWhitespace);
        }

        if let Some((scheme, rest)) = raw.split_once("://") {
            if scheme != "https" && scheme != "ssh" {
                return Err(RepoUrlError::UnsupportedScheme);
            }
            if scheme == "https" && (rest.contains('?') || rest.contains('#')) {
                return Err(RepoUrlError::InvalidPath);
            }
            let (authority, path) = rest.split_once('/').ok_or(RepoUrlError::InvalidPath)?;
            if authority.is_empty() || path.is_empty() {
                return Err(RepoUrlError::InvalidPath);
            }
            let (userinfo, host_port) = match authority.rsplit_once('@') {
                Some((user, host)) => (Some(user), host),
                None => (None, authority),
            };
            if let Some(user) = userinfo {
                if scheme == "https" {
                    return Err(RepoUrlError::CredentialsInUrl);
                }
                validate_ssh_username(user)?;
            }
            let (host, port) = match host_port.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (host_port, None),
            };
            if host.is_empty() || host.starts_with('-') || host.contains('/') {
                return Err(RepoUrlError::InvalidHost);
            }
            if let Some(port) = port {
                validate_port(port)?;
            }
            return Ok(Self(raw.to_owned()));
        }

        if raw.contains("::")
            || raw.starts_with('/')
            || raw.starts_with('.')
            || raw.starts_with('-')
        {
            return Err(RepoUrlError::UnsupportedScheme);
        }

        // SCP style: user@host:path
        let (left, path) = raw.split_once(':').ok_or(RepoUrlError::UnsupportedScheme)?;
        let (user, host) = left
            .split_once('@')
            .ok_or(RepoUrlError::UnsupportedScheme)?;
        validate_ssh_username(user)?;
        if host.is_empty() || host.starts_with('-') || host.contains('/') || path.is_empty() {
            return Err(RepoUrlError::InvalidHost);
        }
        Ok(Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for RepoUrl {
    type Err = RepoUrlError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl fmt::Display for RepoUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn validate_port(port: &str) -> Result<(), RepoUrlError> {
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(RepoUrlError::InvalidPort);
    }
    match port.parse::<u16>() {
        Ok(0) | Err(_) => Err(RepoUrlError::InvalidPort),
        Ok(_) => Ok(()),
    }
}

fn validate_ssh_username(user: &str) -> Result<(), RepoUrlError> {
    if user.is_empty()
        || user.starts_with('-')
        || user.contains(':')
        || user.contains('/')
        || user.to_ascii_lowercase().contains("%2f")
    {
        return Err(RepoUrlError::CredentialsInUrl);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn repo_url_rejects_local_path_lookalikes_and_option_like_components() {
        let invalid = [
            // Dangerous schemes and local paths
            "ext::sh",
            "ext::sh -c id",
            "file:///etc/passwd",
            "/tmp/local-repo",
            "http://insecure.example/repo.git",
            "a@b/c:d",
            ".git@host:r.git",
            "git@host::r.git",
            "https://github.com/",
            // Credentials, userinfo, query, and fragment
            "https://ghp_secret@github.com/org/r.git",
            "https://u:ghp_secret@github.com/org/r.git",
            "https://github.com/org/r.git?token=secret",
            "https://github.com/org/r.git#frag",
            "ssh://u:pass@github.com/org/r.git",
            "ssh://u%2Fevil@github.com/org/r.git",
            "git/evil@github.com:org/r.git",
            // Option-like usernames and hosts, and invalid ports
            "ssh://-oProxyCommand=x@host/r",
            "ssh://-oProxyCommand=evil/repo",
            "-oProxyCommand=x@host:r.git",
            "git@-oProxyCommand=x:r.git",
            "git@:r.git",
            "ssh://git@host:abc/r",
            "ssh://git@host:+22/r",
            "ssh://git@host:0/r",
            "ssh://git@host:70000/r",
            "https://github.com/a/b\n--upload-pack=evil",
            "https://github.com/a/b c",
            "https://github.com/a/b\0c",
        ];
        for raw in invalid {
            assert!(
                raw.parse::<RepoUrl>().is_err(),
                "expected rejection for {raw:?}"
            );
        }

        let valid = [
            "https://github.com/accidental-two-timer-sam-woof/rosamta-waterfall.git",
            "ssh://git@github.com:22/accidental-two-timer-sam-woof/rosamta-waterfall.git",
            "git@github.com:accidental-two-timer-sam-woof/rosamta-waterfall.git",
        ];
        for raw in valid {
            let parsed = raw.parse::<RepoUrl>().expect("expected valid RepoUrl");
            assert_eq!(format!("{parsed}"), raw);
            assert_eq!(parsed.as_str(), raw);
        }
    }
}
