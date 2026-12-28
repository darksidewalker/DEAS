//! The part of `rfd` the services use. On a server the question goes to the browser that called
//! the command; without one, a dialog is cancelled at once.
use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    File,
    Files,
    Folder,
    Save,
    Confirm,
}
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub name: String,
    pub endings: Vec<String>,
}
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub filters: Vec<Filter>,
    /// The suggested file name of a save dialog.
    pub name: String,
    pub folder: Option<PathBuf>,
}
impl Question {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            title: String::new(),
            text: String::new(),
            filters: Vec::new(),
            name: String::new(),
            folder: None,
        }
    }
}
/// `None` is cancel; a confirmation answers with an empty list.
pub type Answer = Option<Vec<PathBuf>>;
pub trait Dialogs: Send + Sync {
    fn ask(&self, question: Question) -> Pin<Box<dyn Future<Output = Answer> + Send + '_>>;
}

tokio::task_local! {
    static DIALOGS: Arc<dyn Dialogs>;
}
/// Runs a command whose dialogs go to `dialogs`.
pub async fn with<F: Future>(dialogs: Arc<dyn Dialogs>, command: F) -> F::Output {
    DIALOGS.scope(dialogs, command).await
}
async fn ask(question: Question) -> Answer {
    let dialogs = DIALOGS.try_with(Arc::clone).ok()?;
    dialogs.ask(question).await
}

#[derive(Debug)]
pub struct FileHandle(PathBuf);
impl FileHandle {
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

pub struct AsyncFileDialog(Question);
impl Default for AsyncFileDialog {
    fn default() -> Self {
        Self::new()
    }
}
impl AsyncFileDialog {
    pub fn new() -> Self {
        Self(Question::new(Kind::File))
    }
    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.0.title = title.into();
        self
    }
    pub fn add_filter(mut self, name: impl Into<String>, endings: &[impl ToString]) -> Self {
        self.0.filters.push(Filter {
            name: name.into(),
            endings: endings.iter().map(ToString::to_string).collect(),
        });
        self
    }
    pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
        self.0.name = name.into();
        self
    }
    pub fn set_directory(mut self, folder: impl AsRef<std::path::Path>) -> Self {
        self.0.folder = Some(folder.as_ref().to_owned());
        self
    }
    pub fn set_can_create_directories(self, _: bool) -> Self {
        self
    }
    async fn one(mut self, kind: Kind) -> Option<FileHandle> {
        self.0.kind = kind;
        ask(self.0).await?.into_iter().next().map(FileHandle)
    }
    pub async fn pick_file(self) -> Option<FileHandle> {
        self.one(Kind::File).await
    }
    pub async fn pick_folder(self) -> Option<FileHandle> {
        self.one(Kind::Folder).await
    }
    pub async fn save_file(self) -> Option<FileHandle> {
        self.one(Kind::Save).await
    }
    pub async fn pick_files(mut self) -> Option<Vec<FileHandle>> {
        self.0.kind = Kind::Files;
        let paths = ask(self.0).await?;
        (!paths.is_empty()).then(|| paths.into_iter().map(FileHandle).collect())
    }
}

pub enum MessageLevel {
    Info,
    Warning,
    Error,
}
pub enum MessageButtons {
    YesNo,
}
#[derive(Debug, PartialEq)]
pub enum MessageDialogResult {
    Yes,
    No,
}
pub struct AsyncMessageDialog(Question);
impl Default for AsyncMessageDialog {
    fn default() -> Self {
        Self::new()
    }
}
impl AsyncMessageDialog {
    pub fn new() -> Self {
        Self(Question::new(Kind::Confirm))
    }
    pub fn set_title(mut self, title: impl Into<String>) -> Self {
        self.0.title = title.into();
        self
    }
    pub fn set_description(mut self, text: impl Into<String>) -> Self {
        self.0.text = text.into();
        self
    }
    pub fn set_level(self, _: MessageLevel) -> Self {
        self
    }
    pub fn set_buttons(self, _: MessageButtons) -> Self {
        self
    }
    pub async fn show(self) -> MessageDialogResult {
        match ask(self.0).await {
            Some(_) => MessageDialogResult::Yes,
            None => MessageDialogResult::No,
        }
    }
}
