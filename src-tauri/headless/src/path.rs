//! The folders DEAS uses for itself.
use crate::Error;
use std::path::{Path, PathBuf};

pub enum BaseDirectory {
    /// Files delivered with DEAS: the `resources` folder beside the executable.
    Resource,
}

pub struct PathResolver<'a>(&'a Path);
impl<'a> PathResolver<'a> {
    pub(crate) fn new(data_dir: &'a Path) -> Self {
        Self(data_dir)
    }
    pub fn app_data_dir(&self) -> Result<PathBuf, Error> {
        Ok(self.0.to_owned())
    }
    /// One folder for both, so that one volume keeps everything.
    pub fn app_local_data_dir(&self) -> Result<PathBuf, Error> {
        Ok(self.0.to_owned())
    }
    pub fn app_cache_dir(&self) -> Result<PathBuf, Error> {
        Ok(self.0.join("cache"))
    }
    pub fn resolve(&self, path: impl AsRef<Path>, base: BaseDirectory) -> Result<PathBuf, Error> {
        match base {
            BaseDirectory::Resource => std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.join("resources").join(path)))
                .ok_or(Error("cannot locate the DEAS executable")),
        }
    }
}
