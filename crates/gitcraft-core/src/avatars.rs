//! Public author pictures. The commit graph can use the repository host.
//! Other views keep the GitHub no-reply and hashed Gravatar lookups.

use sha2::{Digest, Sha256};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Larger answers are not pictures GitCraft asked for.
const MAX_BYTES: usize = 512 * 1024;

/// The picture's address at `px` pixels, or `None` for something that isn't an address.
pub fn url(email: &str, px: u32) -> Option<String> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') {
        return None;
    }
    let hash: String = Sha256::digest(email.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("https://gravatar.com/avatar/{hash}?s={px}&d=404"))
}

/// The GitHub picture of a GitHub no-reply address: by account id (`123+name@…`), else by login (`name@…`).
pub fn github_url(email: &str, px: u32) -> Option<String> {
    let email = email.trim().to_lowercase();
    let local = email.strip_suffix("@users.noreply.github.com")?;
    let valid = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    match local.split_once('+') {
        Some((id, _)) if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) => Some(format!("https://avatars.githubusercontent.com/u/{id}?s={px}")),
        None if valid(local) => Some(format!("https://github.com/{local}.png?size={px}")),
        _ => None,
    }
}


/// Sanitized provider hint. Never keep the actual remote URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source(Provider);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Provider {
    Github(String),
    Gitlab(String),
}

/// Read the existing remote listing once per snapshot. Prefer origin's fetch URL.
pub(crate) fn remote_hint(list: &str) -> (Vec<String>, Option<Source>) {
    let mut names = Vec::new();
    let mut selected = None;
    for line in list.lines() {
        let (name, location) = line.split_once('\t').unwrap_or((line.trim(), ""));
        if name.is_empty() { continue; }
        if names.last().map(String::as_str) != Some(name) { names.push(name.to_owned()); }
        if let Some((address, _)) = location.split_once(" (fetch)") {
            if name == "origin" || selected.is_none() { selected = Some(address); }
        }
    }
    (names, selected.and_then(Source::from_remote))
}

impl Source {
    fn from_remote(address: &str) -> Option<Self> {
        if !["git@", "https://", "ssh://", "git://"].iter().any(|prefix| address.starts_with(prefix)) { return None; }
        let remote = crate::hosting::parse_remote(address, "")?;
        match remote.service.as_str() {
            "github" => {
                let (owner, repo) = remote.path.split_once('/')?;
                if ![owner, repo].iter().all(|s| !matches!(*s, "" | "." | "..")
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))) {
                    return None;
                }
                Some(Self(Provider::Github(remote.path)))
            }
            "gitlab" | "gitlab-self" => {
                // parse_remote only recognizes gitlab.com and the configured GitLab host.
                let base = url::Url::parse(&format!("https://{}/", remote.host)).ok()?;
                if !base.username().is_empty() || base.password().is_some() || base.path() != "/"
                    || base.fragment().is_some() || base.query().is_some() { return None; }
                Some(Self(Provider::Gitlab(base.origin().ascii_serialization())))
            }
            _ => None,
        }
    }

    pub fn key(&self, email: &str) -> String {
        match &self.0 {
            Provider::Github(repo) => format!("github:{repo}\0{email}"),
            Provider::Gitlab(host) => format!("gitlab:{host}\0{email}"),
        }
    }

    fn lookup(&self, email: &str, sha: &str, px: u32) -> Option<url::Url> {
        match &self.0 {
            Provider::Github(repo) => {
                if !matches!(sha.len(), 40 | 64) || !sha.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
                url::Url::parse(&format!("https://api.github.com/repos/{repo}/commits/{sha}?per_page=1")).ok()
            }
            Provider::Gitlab(host) => {
                let mut request = url::Url::parse(&format!("{host}/api/v4/avatar")).ok()?;
                request.query_pairs_mut().append_pair("email", email).append_pair("size", &px.to_string());
                Some(request)
            }
        }
    }

    fn picture(&self, data: &serde_json::Value, email: &str, px: u32) -> Option<String> {
        match &self.0 {
            Provider::Github(_) => {
                let author = data["commit"]["author"]["email"].as_str()?;
                if !author.eq_ignore_ascii_case(email) { return None; }
                let id = data["author"]["id"].as_u64()?;
                Some(format!("https://avatars.githubusercontent.com/u/{id}?s={px}"))
            }
            Provider::Gitlab(host) => {
                let image = url::Url::parse(data["avatar_url"].as_str()?).ok()?;
                // Only uploaded user pictures. Gravatar fallbacks and identicons are
                // handled separately with d=404 to preserve the initials fallback.
                if image.origin().ascii_serialization() != *host || !image.username().is_empty()
                    || image.password().is_some() || !image.path().starts_with("/uploads/-/system/user/avatar/") {
                    return None;
                }
                Some(image.to_string())
            }
        }
    }
}

/// Fixed-size disk cache with 1,024 slots. Compare the full digest in each
/// slot before accepting a hit, including a cached absence.
struct Slot {
    path: std::path::PathBuf,
    digest: [u8; 32],
}

impl Slot {
    fn new(dir: &std::path::Path, key: &str, px: u32) -> Self {
        let mut hash = Sha256::new();
        hash.update(px.to_be_bytes());
        hash.update(key.as_bytes());
        let digest: [u8; 32] = hash.finalize().into();
        let bucket = u16::from_be_bytes([digest[0], digest[1]]) % 1024;
        Self { path: dir.join(format!("{bucket:03x}.avatar")), digest }
    }

    fn read(&self) -> Option<Option<Vec<u8>>> {
        use std::io::Read;
        if !self.path.symlink_metadata().ok()?.is_file() { return None; }
        let mut file = std::fs::File::open(&self.path).ok()?;
        let age = file.metadata().ok()?.modified().ok()?.elapsed().ok()?;
        let mut digest = [0u8; 32];
        file.read_exact(&mut digest).ok()?;
        if digest != self.digest || age >= Duration::from_secs(86400) { return None; }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
        match bytes.len() {
            0 if age < Duration::from_secs(900) => Some(None),
            1..=MAX_BYTES => Some(Some(bytes)),
            _ => None,
        }
    }

    fn store(&self, image: Option<&[u8]>) -> std::io::Result<()> {
        use std::io::Write;
        let dir = self.path.parent().expect("cache directory");
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&self.digest)?;
        if let Some(bytes) = image { temp.write_all(bytes)?; }
        temp.persist(&self.path)?;
        Ok(())
    }
}

async fn download(client: &reqwest::Client, address: &str) -> Result<Option<Vec<u8>>, String> {
    let mut response = client.get(address).send().await.map_err(crate::hosting::transport_error)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND { return Ok(None); }
    if !response.status().is_success() {
        return Err(tr!("core-hosting-avatar-response", status = response.status()));
    }
    let too_large = || Err(tr!("core-hosting-the-picture-is-too-large").to_owned());
    if response.content_length().is_some_and(|n| n > MAX_BYTES as u64) { return too_large(); }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(crate::hosting::transport_error)? {
        if bytes.len() + chunk.len() > MAX_BYTES { return too_large(); }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(bytes))
}

pub fn fetch(email: &str, px: u32) -> Result<Option<Vec<u8>>, String> {
    fetch_author(email, px, None, "")
}

/// Public, unauthenticated requests only. The GitHub lookup uses the existing
/// commit ID, so it does not send an author's email as a search query.
pub fn fetch_author(email: &str, px: u32, source: Option<&Source>, sha: &str) -> Result<Option<Vec<u8>>, String> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 320 || email.chars().any(char::is_control) { return Ok(None); }
    let key = source.map_or_else(|| email.clone(), |host| host.key(&email));
    let slot = crate::paths::prepare_data_dir().ok().map(|dir| Slot::new(&dir.join("avatars"), &key, px));
    if let Some(hit) = slot.as_ref().and_then(Slot::read) { return Ok(hit); }
    let _ = rustls::crypto::ring::default_provider().install_default();
    let picture = crate::runtime().block_on(async {
        let policy = reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() > 3 || a.url().scheme() != "https" || !a.url().username().is_empty()
                || a.url().password().is_some() || a.url().port().is_some()
                || !matches!(a.url().host_str(), Some("avatars.githubusercontent.com" | "gravatar.com" | "www.gravatar.com" | "secure.gravatar.com")) {
                a.stop()
            } else {
                a.follow()
            }
        });
        let client = reqwest::Client::builder().redirect(policy).referer(false).timeout(TIMEOUT)
            .user_agent(concat!("GitCraft/", env!("CARGO_PKG_VERSION"))).build().map_err(|e| e.to_string())?;
        if let Some(address) = github_url(&email, px) { return download(&client, &address).await; }
        if let Some(host) = source {
            if let Some(request) = host.lookup(&email, sha, px) {
                if let Ok(Some(bytes)) = download(&client, request.as_str()).await {
                    if let Ok(data) = serde_json::from_slice(&bytes) {
                        if let Some(address) = host.picture(&data, &email, px) {
                            if let Ok(Some(image)) = download(&client, &address).await { return Ok(Some(image)); }
                        }
                    }
                }
            }
        }
        let Some(address) = url(&email, px) else { return Ok(None) };
        download(&client, &address).await
    })?;
    if let Some(slot) = slot { let _ = slot.store(picture.as_deref()); }
    Ok(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_hashed_trimmed_and_lower_case() {
        // SHA-256 of "test@example.com".
        let want = "https://gravatar.com/avatar/973dfe463ec85785f5f95af5ba3906eedb2d931c24e69824a89ea65dba4e813b?s=64&d=404";
        assert_eq!(url("  Test@Example.com ", 64).as_deref(), Some(want));
        assert_eq!(url("not an address", 64), None);
        assert_eq!(url("", 64), None);
    }

    #[test]
    fn github_no_reply_addresses_use_the_github_picture() {
        assert_eq!(github_url("12345+octo@users.noreply.github.com", 64).as_deref(), Some("https://avatars.githubusercontent.com/u/12345?s=64"));
        assert_eq!(github_url("octo-cat@users.noreply.github.com", 64).as_deref(), Some("https://github.com/octo-cat.png?size=64"));
        assert_eq!(github_url("someone@example.com", 64), None);
        assert_eq!(github_url("../x@users.noreply.github.com", 64), None);
    }

    #[test]
    fn snapshot_keeps_remote_names_but_only_uses_the_preferred_fetch_host() {
        let list = "fork\tgit@gitlab.com:team/test.git (fetch)\n\
                    fork\tgit@gitlab.com:team/test.git (push)\n\
                    origin\thttps://github.com/owner/example.git (fetch) [blob:none]\n\
                    origin\thttps://gitlab.com/elsewhere/test.git (push)\n";
        let (names, hint) = remote_hint(list);
        assert_eq!(names, ["fork", "origin"]);
        assert_eq!(hint.unwrap().0, Provider::Github("owner/example".into()));
        assert!(remote_hint("origin\tfile:///tmp/project (fetch)").1.is_none());
        assert!(Source::from_remote("https://github.com/../test").is_none());
        assert!(Source::from_remote("https://gitlab.com.invalid/a/b").is_none());
    }

    #[test]
    fn github_commit_uses_matching_author_account_only() {
        let source = Source::from_remote("git@github.com:owner/project.git").unwrap();
        let sha = "a".repeat(40);
        let email = "person@example.com";
        let request = source.lookup(email, &sha, 64).unwrap();
        assert_eq!(request.host_str(), Some("api.github.com"));
        assert_eq!(request.path(), format!("/repos/owner/project/commits/{sha}"));
        assert!(!request.as_str().contains(email));
        assert!(source.lookup(email, "HEAD", 64).is_none());
        let data = serde_json::json!({"commit":{"author":{"email":"Person@example.com"}},"author":{"id":42},"committer":{"id":9}});
        assert_eq!(source.picture(&data, email, 64).unwrap(), "https://avatars.githubusercontent.com/u/42?s=64");
        assert!(source.picture(&data, "someone@example.com", 64).is_none());
        assert!(source.picture(&serde_json::Value::Null, email, 64).is_none());
    }

    #[test]
    fn gitlab_uses_encoded_email_and_only_uploaded_pictures_on_the_same_host() {
        let source = Source::from_remote("https://gitlab.com/group/sub/project.git").unwrap();
        let email = "a+b@example.com";
        let request = source.lookup(email, "", 64).unwrap();
        assert_eq!(request.as_str(), "https://gitlab.com/api/v4/avatar?email=a%2Bb%40example.com&size=64");
        let picture = |s| source.picture(&serde_json::json!({"avatar_url":s}), email, 64);
        let valid = "https://gitlab.com/uploads/-/system/user/avatar/42/face.png";
        assert_eq!(picture(valid).as_deref(), Some(valid));
        for fallback in [
            "https://www.gravatar.com/avatar/abc?d=identicon",
            "https://gitlab.com/assets/no_avatar.png",
            "https://gitlab.com/uploads/-/system/project/avatar/11/logo.png",
            "https://example.com/uploads/-/system/user/avatar/11/a.png",
            "http://gitlab.com/uploads/-/system/user/avatar/11/a.png"
        ] {
            assert!(picture(fallback).is_none(), "{fallback}");
        }
    }

    #[test]
    fn disk_cache_is_bounded_and_validates_the_full_identity() {
        let temp = tempfile::tempdir().unwrap();
        let key = "person@example.com";
        let slot = Slot::new(temp.path(), key, 64);
        assert_eq!(slot.read(), None);
        slot.store(Some(b"image")).unwrap();
        assert_eq!(Slot::new(temp.path(), key, 64).read(), Some(Some(b"image".to_vec())));
        assert_eq!(Slot::new(temp.path(), key, 128).read(), None);
        let wrong = Slot { path: slot.path.clone(), digest: [0; 32] };
        assert_eq!(wrong.read(), None);
        assert!(!slot.path.to_string_lossy().contains(key));
        slot.store(None).unwrap();
        assert_eq!(slot.read(), Some(None));
        slot.store(Some(&vec![0; MAX_BYTES+1])).unwrap();
        assert_eq!(slot.read(), None);
    }
}
