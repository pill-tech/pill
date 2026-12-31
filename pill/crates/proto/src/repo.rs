//! A repository's name, as one is told among others whichever way it is
//! written: `Owner/Name`, `https://host/owner/name.git` and
//! `git@host:owner/name` are all `owner/name`.

/// A repository as one names it, to tell it among others: its path on its
/// forge (an address's scheme, any user or key, and its host dropped; an
/// SCP-like `git@host:` too), in lowercase, with no `/` around it and no
/// `.git` after it. Never holds a key: what was before an `@` is dropped.
pub fn repo_key(repo: &str) -> String {
    let repo = repo.trim().to_ascii_lowercase();
    let path = match repo.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path).to_owned(),
        None => {
            let rest = repo.rsplit_once('@').map_or(repo.as_str(), |(_, rest)| rest);
            match rest.split_once(':') {
                // `host:owner/name`, as `git@host:owner/name` leaves it.
                Some((host, path)) if !host.contains('/') => path.to_owned(),
                _ => rest.to_owned(),
            }
        }
    };
    let path = path.trim_matches('/');
    path.strip_suffix(".git").unwrap_or(path).trim_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_has_one_key_however_it_is_written() {
        for written in ["owner/repo", " Owner/Repo ", "owner/repo.git", "/owner/repo/", "https://github.com/Owner/Repo.git", "https://github.com:8443/owner/repo/", "ssh://git@github.com:22/owner/repo.git", "git@github.com:Owner/Repo.git"] {
            assert_eq!(repo_key(written), "owner/repo", "{written}");
        }
        assert_eq!(repo_key("https://gitlab.com/group/sub/repo"), "group/sub/repo");
        assert_eq!(repo_key(""), "");
        assert_eq!(repo_key("https://github.com"), "");
        // What was before an `@` is never in it.
        for keyed in ["ghp_LEAK@github.com/acme/site", "https://u:ghp_LEAK@github.com/acme/site"] {
            assert!(!repo_key(keyed).contains("ghp_leak"));
        }
    }
}
