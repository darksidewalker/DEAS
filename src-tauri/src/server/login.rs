//! One password, server-side sessions, and a brake on guessing.
use argon2::{
    password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier},
    Argon2,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::Write,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const FILE: &str = "server-login.json";
pub const MIN_PASSWORD: usize = 12;
const MAX_PASSWORD: usize = 1024;
/// A session ends this long after its last use, and after `SESSION_LIFE` in any case.
const SESSION_IDLE: Duration = Duration::from_secs(12 * 3600);
const SESSION_LIFE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long a repeated password entry allows host control.
const CONFIRMED: Duration = Duration::from_secs(10 * 60);
const MAX_SESSIONS: usize = 32;
const MAX_DEVICES: usize = 16;
const FREE_ATTEMPTS: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(60);
const MAX_BRAKES: usize = 4096;

/// SHA-256 of a random token; the token itself is only in the browser.
pub type Key = [u8; 32];

fn key(token: &str) -> Key {
    Sha256::digest(token.as_bytes()).into()
}
pub fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "The system offers no random numbers")?;
    use base64::Engine;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stored {
    password_hash: String,
    /// Browsers that logged in before, as hashes of their token.
    #[serde(default)]
    known_browsers: Vec<String>,
}

struct Session {
    created: Instant,
    used: Instant,
    confirmed: Option<Instant>,
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Caller {
    Known(Key),
    Stranger(IpAddr),
}
struct Brake {
    failures: u32,
    until: Instant,
}
impl Brake {
    fn hold(&mut self, now: Instant) {
        let over = self.failures.saturating_sub(FREE_ATTEMPTS);
        if over > 0 {
            self.until = now + Duration::from_secs(1 << over.min(6)).min(MAX_WAIT);
        }
    }
}
struct Inner {
    stored: Stored,
    sessions: HashMap<Key, Session>,
    brakes: HashMap<Caller, Brake>,
}
#[derive(Clone)]
pub struct Login {
    inner: Arc<Mutex<Inner>>,
    path: Arc<PathBuf>,
    /// Password checks are slow and use much memory on purpose; never many at once.
    checks: Arc<tokio::sync::Semaphore>,
}

#[derive(Debug, PartialEq)]
pub enum Refusal {
    Wrong,
    Wait(Duration),
    Failed,
}
#[derive(Debug)]
pub struct Entry {
    pub session: String,
    /// Set when this browser was not known yet.
    pub browser: Option<String>,
}

fn hash(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|_| "Cannot hash the password".into())
}
fn matches(password: &str, hash: &str) -> bool {
    password.len() <= MAX_PASSWORD
        && PasswordHash::new(hash).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(password.as_bytes(), &hash)
                .is_ok()
        })
}

/// Replaces an owner-only file in one step.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    // tempfile creates its files with mode 0600.
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

impl Login {
    /// Opens the stored login. `supplied` replaces the password; without one and without a stored
    /// login a strong password is made and returned, to be shown once.
    pub fn open(data: &Path, supplied: Option<String>) -> Result<(Self, Option<String>), String> {
        let path = data.join(FILE);
        let mut stored = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
                format!(
                    "{} is damaged; delete it to set a new password",
                    path.display()
                )
            })?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Stored::default(),
            Err(error) => return Err(format!("Cannot read {}: {error}", path.display())),
        };
        let mut generated = None;
        let password = match supplied {
            Some(password) => {
                if password.chars().count() < MIN_PASSWORD || password.len() > MAX_PASSWORD {
                    return Err(format!(
                        "The password needs {MIN_PASSWORD} to {MAX_PASSWORD} characters"
                    ));
                }
                (!matches(&password, &stored.password_hash)).then_some(password)
            }
            None if stored.password_hash.is_empty() => {
                generated = Some(random_token()?);
                generated.clone()
            }
            None => None,
        };
        if let Some(password) = password {
            // A new password also forgets the browsers that knew the old one.
            stored = Stored {
                password_hash: hash(&password)?,
                known_browsers: Vec::new(),
            };
            serde_json::to_vec(&stored)
                .map_err(std::io::Error::from)
                .and_then(|bytes| write_private(&path, &bytes))
                .map_err(|error| format!("Cannot write {}: {error}", path.display()))?;
        }
        let login = Self {
            inner: Arc::new(Mutex::new(Inner {
                stored,
                sessions: HashMap::new(),
                brakes: HashMap::new(),
            })),
            path: Arc::new(path),
            checks: Arc::new(tokio::sync::Semaphore::new(2)),
        };
        Ok((login, generated))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Someone who guesses from outside slows down only strangers: a browser that logged in
    /// before has a brake of its own.
    fn caller(inner: &Inner, browser: Option<&str>, peer: IpAddr) -> Caller {
        browser
            .map(key)
            .filter(|key| inner.stored.known_browsers.contains(&hex(key)))
            .map_or(Caller::Stranger(peer), Caller::Known)
    }

    async fn verify(
        &self,
        password: String,
        browser: Option<&str>,
        peer: IpAddr,
    ) -> Result<Caller, Refusal> {
        let now = Instant::now();
        let (caller, hash) = {
            let mut inner = self.lock();
            let caller = Self::caller(&inner, browser, peer);
            if inner.brakes.len() >= MAX_BRAKES {
                inner.brakes.retain(|_, brake| brake.until > now);
            }
            let full = inner.brakes.len() >= MAX_BRAKES;
            let brake = match inner.brakes.get_mut(&caller) {
                Some(brake) => brake,
                None if full => return Err(Refusal::Wait(MAX_WAIT)),
                None => inner.brakes.entry(caller).or_insert(Brake {
                    failures: 0,
                    until: now,
                }),
            };
            if brake.until > now {
                return Err(Refusal::Wait(brake.until - now));
            }
            // Counted before the check, so parallel guesses cannot slip through.
            brake.failures += 1;
            brake.hold(now);
            (caller, inner.stored.password_hash.clone())
        };
        let _permit = self.checks.acquire().await.map_err(|_| Refusal::Failed)?;
        let good = tokio::task::spawn_blocking(move || matches(&password, &hash))
            .await
            .map_err(|_| Refusal::Failed)?;
        if !good {
            // The wait starts when the answer does: a slow check must not use it up.
            if let Some(brake) = self.lock().brakes.get_mut(&caller) {
                brake.hold(Instant::now());
            }
            return Err(Refusal::Wrong);
        }
        self.lock().brakes.remove(&caller);
        Ok(caller)
    }

    pub async fn log_in(
        &self,
        password: String,
        browser: Option<&str>,
        peer: IpAddr,
    ) -> Result<Entry, Refusal> {
        let caller = self.verify(password, browser, peer).await?;
        let session = random_token().map_err(|_| Refusal::Failed)?;
        let fresh = match caller {
            Caller::Known(_) => None,
            Caller::Stranger(_) => Some(random_token().map_err(|_| Refusal::Failed)?),
        };
        let now = Instant::now();
        let mut inner = self.lock();
        inner.sessions.retain(|_, session| alive(session, now));
        if inner.sessions.len() >= MAX_SESSIONS {
            let oldest = inner
                .sessions
                .iter()
                .min_by_key(|(_, s)| s.used)
                .map(|(k, _)| *k);
            oldest.map(|key| inner.sessions.remove(&key));
        }
        inner.sessions.insert(
            key(&session),
            Session {
                created: now,
                used: now,
                confirmed: Some(now),
            },
        );
        if let Some(browser) = &fresh {
            let known = &mut inner.stored.known_browsers;
            known.push(hex(&key(browser)));
            let extra = known.len().saturating_sub(MAX_DEVICES);
            known.drain(..extra);
            // Losing this only costs the separate brake.
            let _ =
                serde_json::to_vec(&inner.stored).map(|bytes| write_private(&self.path, &bytes));
        }
        Ok(Entry {
            session,
            browser: fresh,
        })
    }

    /// The key of a living session; using it keeps it alive.
    pub fn session(&self, token: &str) -> Option<Key> {
        self.session_at(token, Instant::now())
    }
    fn session_at(&self, token: &str, now: Instant) -> Option<Key> {
        let key = key(token);
        let mut inner = self.lock();
        let session = inner.sessions.get_mut(&key)?;
        if !alive(session, now) {
            inner.sessions.remove(&key);
            return None;
        }
        session.used = now;
        Some(key)
    }
    /// Without counting as use: an open page alone does not keep a session alive.
    pub fn is_alive(&self, key: &Key) -> bool {
        self.lock()
            .sessions
            .get(key)
            .is_some_and(|session| alive(session, Instant::now()))
    }
    pub fn is_confirmed(&self, key: &Key) -> bool {
        self.confirmed_at(key, Instant::now())
    }
    fn confirmed_at(&self, key: &Key, now: Instant) -> bool {
        self.lock().sessions.get(key).is_some_and(|session| {
            session
                .confirmed
                .is_some_and(|at| now.saturating_duration_since(at) < CONFIRMED)
        })
    }
    pub async fn confirm(
        &self,
        session: &Key,
        password: String,
        browser: Option<&str>,
        peer: IpAddr,
    ) -> Result<(), Refusal> {
        self.verify(password, browser, peer).await?;
        match self.lock().sessions.get_mut(session) {
            Some(session) => session.confirmed = Some(Instant::now()),
            None => return Err(Refusal::Failed),
        }
        Ok(())
    }
    /// As if the last password entry were long ago.
    #[cfg(test)]
    pub fn forget_confirmation(&self) {
        for session in self.lock().sessions.values_mut() {
            session.confirmed = None;
        }
    }
    pub fn log_out(&self, key: &Key) {
        self.lock().sessions.remove(key);
    }
    pub fn end_all(&self) {
        self.lock().sessions.clear();
    }
}

fn alive(session: &Session, now: Instant) -> bool {
    now.saturating_duration_since(session.used) < SESSION_IDLE
        && now.saturating_duration_since(session.created) < SESSION_LIFE
}
fn hex(key: &Key) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const PASSWORD: &str = "a long fixture password";
    const PEER: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

    fn open(data: &Path) -> Login {
        Login::open(data, Some(PASSWORD.into())).unwrap().0
    }
    async fn enter(login: &Login, password: &str, browser: Option<&str>) -> Result<Entry, Refusal> {
        login.log_in(password.into(), browser, PEER).await
    }

    #[test]
    fn the_password_is_made_once_and_stored_only_as_a_private_hash() {
        let data = tempfile::tempdir().unwrap();
        let (_, first) = Login::open(data.path(), None).unwrap();
        let first = first.unwrap();
        assert!(first.len() >= 40);
        assert!(Login::open(data.path(), None).unwrap().1.is_none());
        let path = data.path().join(FILE);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("$argon2id$") && !text.contains(&first));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(Login::open(data.path(), Some("short".into())).is_err());
        std::fs::write(&path, "{").unwrap();
        assert!(
            Login::open(data.path(), None).is_err(),
            "a damaged login must not open"
        );
    }

    #[tokio::test]
    async fn sessions_expire_and_can_be_ended() {
        let data = tempfile::tempdir().unwrap();
        let login = open(data.path());
        assert_eq!(
            enter(&login, "wrong", None).await.unwrap_err(),
            Refusal::Wrong
        );
        let a = enter(&login, PASSWORD, None).await.unwrap().session;
        let b = enter(&login, PASSWORD, None).await.unwrap().session;
        assert_ne!(a, b);
        let now = Instant::now();
        let key = login.session(&a).unwrap();
        assert!(login.session("").is_none() && login.session("guess").is_none());
        assert!(login.confirmed_at(&key, now));
        assert!(!login.confirmed_at(&key, now + CONFIRMED + Duration::from_secs(1)));
        assert!(login
            .session_at(&a, now + SESSION_IDLE + Duration::from_secs(1))
            .is_none());
        assert!(login.session(&a).is_none(), "an expired session is gone");
        // Used all the time, it still ends.
        let step = SESSION_IDLE / 2;
        let mut at = now;
        while at < now + SESSION_LIFE - step {
            assert!(login.session_at(&b, at).is_some());
            at += step;
        }
        assert!(login
            .session_at(&b, now + SESSION_LIFE + Duration::from_secs(1))
            .is_none());
        let c = enter(&login, PASSWORD, None).await.unwrap().session;
        login.end_all();
        assert!(login.session(&c).is_none());
    }

    #[tokio::test]
    async fn guessing_slows_strangers_but_not_a_known_browser() {
        let data = tempfile::tempdir().unwrap();
        let login = open(data.path());
        let known = enter(&login, PASSWORD, None)
            .await
            .unwrap()
            .browser
            .unwrap();
        for _ in 0..=FREE_ATTEMPTS {
            assert_eq!(
                enter(&login, "wrong", None).await.unwrap_err(),
                Refusal::Wrong
            );
        }
        // Even the right password waits now, so an answer tells a guesser nothing.
        assert!(matches!(
            enter(&login, PASSWORD, None).await,
            Err(Refusal::Wait(_))
        ));
        assert!(matches!(
            enter(&login, PASSWORD, Some("made up")).await,
            Err(Refusal::Wait(_))
        ));
        assert!(enter(&login, PASSWORD, Some(&known)).await.is_ok());
        // Known browsers survive a restart, but not a new password.
        let again = open(data.path());
        assert!(enter(&again, PASSWORD, Some(&known))
            .await
            .unwrap()
            .browser
            .is_none());
        let changed = Login::open(data.path(), Some("another long password".into()))
            .unwrap()
            .0;
        let entry = enter(&changed, "another long password", Some(&known))
            .await
            .unwrap();
        assert!(entry.browser.is_some());
    }
}
