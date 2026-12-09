use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{Error, SlackClient};

/// A file to upload, and where to share it.
///
/// ```
/// use laravel_slack::Upload;
///
/// let upload = Upload::new("report.csv", b"day,deploys\nmon,4\n".to_vec())
///     .title("Deploys this week")
///     .channel("C0123ABC")
///     .comment("Here's this week's report.");
/// ```
#[derive(Debug, Clone)]
pub struct Upload {
    filename: String,
    content: Vec<u8>,
    title: Option<String>,
    channel_id: Option<String>,
    initial_comment: Option<String>,
    thread_ts: Option<String>,
}

impl Upload {
    /// A file with this name and content. Without a [`channel`](Self::channel), it's shared
    /// nowhere.
    pub fn new(filename: impl Into<String>, content: impl Into<Vec<u8>>) -> Self {
        Self {
            filename: filename.into(),
            content: content.into(),
            title: None,
            channel_id: None,
            initial_comment: None,
            thread_ts: None,
        }
    }

    /// The title Slack shows instead of the filename.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Share the file in this channel.
    #[must_use]
    pub fn channel(mut self, channel_id: impl Into<String>) -> Self {
        self.channel_id = Some(channel_id.into());
        self
    }

    /// The message posted with the file.
    #[must_use]
    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.initial_comment = Some(comment.into());
        self
    }

    /// Share the file in the thread of the message at this timestamp.
    #[must_use]
    pub fn thread(mut self, ts: impl Into<String>) -> Self {
        self.thread_ts = Some(ts.into());
        self
    }
}

/// Where `files.getUploadURLExternal` takes the file's bytes. The URL is a secret.
#[derive(Clone, Deserialize)]
pub struct UploadUrl {
    /// The URL to post the bytes to.
    pub upload_url: String,
    /// The file's ID.
    pub file_id: String,
}

impl std::fmt::Debug for UploadUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UploadUrl")
            .field("upload_url", &"[redacted]")
            .field("file_id", &self.file_id)
            .finish()
    }
}

/// A file in Slack.
#[derive(Debug, Clone, Deserialize)]
pub struct File {
    /// The file's ID, as in `F0123ABC`.
    pub id: String,
    /// The file's title.
    pub title: Option<String>,
    /// The rest of Slack's file object.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The `files.*` methods of Slack's upload flow, which replaced `files.upload`.
impl SlackClient {
    /// Upload a file and share it: `files.getUploadURLExternal`, the bytes to its URL, then
    /// `files.completeUploadExternal`.
    ///
    /// ```no_run
    /// # async fn example(slack: &laravel_slack::SlackClient) -> laravel::Result<()> {
    /// use laravel_slack::Upload;
    ///
    /// let file = slack.upload(Upload::new("report.csv", "day,deploys\n").channel("C0123ABC")).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] for Slack's refusal of any of the three steps.
    pub async fn upload(&self, mut upload: Upload) -> Result<File, Error> {
        let url = self
            .files_get_upload_url_external(&upload.filename, upload.content.len())
            .await?;
        crate::api::client::upload(&url.upload_url, std::mem::take(&mut upload.content)).await?;

        self.files_complete_upload_external(&url.file_id, &upload)
            .await
    }

    /// `files.getUploadURLExternal`: where to upload a file of `length` bytes.
    ///
    /// # Errors
    ///
    /// As [`upload`](Self::upload).
    pub async fn files_get_upload_url_external(
        &self,
        filename: &str,
        length: usize,
    ) -> Result<UploadUrl, Error> {
        let length = length.to_string();
        self.call_form(
            "files.getUploadURLExternal",
            [("filename", filename), ("length", &length)],
        )
        .await
    }

    /// `files.completeUploadExternal`: finish the upload of `file_id`, with `upload`'s title, and
    /// share it where `upload` says.
    ///
    /// # Errors
    ///
    /// As [`upload`](Self::upload).
    pub async fn files_complete_upload_external(
        &self,
        file_id: &str,
        upload: &Upload,
    ) -> Result<File, Error> {
        #[derive(Deserialize)]
        struct Completed {
            files: Vec<File>,
        }

        let title = upload.title.as_deref().unwrap_or(&upload.filename);
        let mut arguments = json!({ "files": [{ "id": file_id, "title": title }] });
        for (name, value) in [
            ("channel_id", &upload.channel_id),
            ("initial_comment", &upload.initial_comment),
            ("thread_ts", &upload.thread_ts),
        ] {
            if let Some(value) = value {
                arguments[name] = value.as_str().into();
            }
        }

        let completed: Completed = self.call("files.completeUploadExternal", arguments).await?;
        completed
            .files
            .into_iter()
            .next()
            .ok_or_else(|| Error::Api {
                method: "files.completeUploadExternal".into(),
                error: "no_file".into(),
                needed: None,
            })
    }
}
