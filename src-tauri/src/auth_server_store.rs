//! Provider keys without an OS keyring: mounted secret files first (read only), then one
//! owner-only file in the data folder.
use super::CredentialStore;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

const FILE: &str = "server-credentials.json";
const MAX_SECRET: u64 = 16 * 1024;

pub struct ServerStore {
    file: PathBuf,
    mounted: Option<PathBuf>,
    /// One writer at a time; the file holds all keys.
    writing: Mutex<()>,
}
impl ServerStore {
    pub fn new(data: &Path, mounted: Option<PathBuf>) -> Self {
        Self {
            file: data.join(FILE),
            mounted,
            writing: Mutex::new(()),
        }
    }
    fn all(&self) -> Result<BTreeMap<String, String>, ()> {
        match std::fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| ()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(_) => Err(()),
        }
    }
    /// `huggingface|https://huggingface.co` is the file `huggingface`.
    fn mounted(&self, account: &str) -> Result<Option<String>, ()> {
        let Some(folder) = &self.mounted else {
            return Ok(None);
        };
        let name = account.split('|').next().unwrap_or_default();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err(());
        }
        let path = folder.join(name);
        match std::fs::metadata(&path) {
            Ok(file) if file.is_file() && file.len() <= MAX_SECRET => {
                let text = std::fs::read_to_string(&path).map_err(|_| ())?;
                Ok(Some(text.trim().to_owned()))
            }
            Ok(_) => Err(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        }
    }
    fn change(&self, change: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<(), ()> {
        let _writing = self.writing.lock().map_err(|_| ())?;
        let mut all = self.all()?;
        change(&mut all);
        let bytes = serde_json::to_vec(&all).map_err(|_| ())?;
        crate::server::login::write_private(&self.file, &bytes).map_err(|_| ())
    }
}
impl CredentialStore for ServerStore {
    fn read(&self, account: &str) -> Result<Option<String>, ()> {
        match self.mounted(account)? {
            Some(value) => Ok(Some(value)),
            None => Ok(self.all()?.remove(account)),
        }
    }
    /// A mounted key is changed where it is mounted, not hidden behind a second one.
    fn write(&self, account: &str, token: &str) -> Result<(), ()> {
        if self.mounted(account)?.is_some() {
            return Err(());
        }
        self.change(|all| {
            all.insert(account.into(), token.into());
        })
    }
    fn delete(&self, account: &str) -> Result<(), ()> {
        if self.mounted(account)?.is_some() {
            return Err(());
        }
        if !self.all()?.contains_key(account) {
            return Ok(());
        }
        self.change(|all| {
            all.remove(account);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HF: &str = "huggingface|https://huggingface.co";

    #[test]
    fn keys_are_kept_in_a_private_file() {
        let data = tempfile::tempdir().unwrap();
        let store = ServerStore::new(data.path(), None);
        assert_eq!(store.read(HF), Ok(None));
        assert_eq!(store.delete(HF), Ok(()));
        assert!(!data.path().join(FILE).exists());
        store.write(HF, "hf-fixture").unwrap();
        assert_eq!(
            ServerStore::new(data.path(), None).read(HF),
            Ok(Some("hf-fixture".into()))
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = data
                .path()
                .join(FILE)
                .metadata()
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        store.delete(HF).unwrap();
        assert_eq!(store.read(HF), Ok(None));
        std::fs::write(data.path().join(FILE), "broken").unwrap();
        assert_eq!(store.read(HF), Err(()));
        assert_eq!(
            store.write(HF, "x"),
            Err(()),
            "a damaged file is not overwritten"
        );
    }

    #[test]
    fn a_mounted_key_wins_and_is_never_changed() {
        let (data, secrets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(secrets.path().join("huggingface"), "hf-mounted\n").unwrap();
        let store = ServerStore::new(data.path(), Some(secrets.path().into()));
        assert_eq!(store.read(HF), Ok(Some("hf-mounted".into())));
        assert_eq!((store.write(HF, "x"), store.delete(HF)), (Err(()), Err(())));
        assert_eq!(store.read("../huggingface|x"), Err(()));
        store.write("github|https://api.github.com", "gh").unwrap();
    }
}
