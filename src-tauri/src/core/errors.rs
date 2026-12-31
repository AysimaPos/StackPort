use serde::Serialize;

use super::text::{msg, Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    NotConfigured,
    NotInstalled,
    AlreadyInstalled,
    AlreadyRunning,
    NotRunning,
    PortInUse,
    DownloadFailed,
    ChecksumMismatch,
    ExtractFailed,
    BuildFailed,
    ConfigInvalid,
    ProcessFailed,
    PermissionDenied,
    AdminCancelled,
    Cancelled,
    InvalidInput,
    NotFound,
    Timeout,
    Conflict,
    /// No space left on the device — a download or an extraction that cannot finish, told apart
    /// from a plain [`Self::Io`] because the only thing the user can do about it is free space.
    DiskFull,
    /// A TLD that was added between the check and the write: the suffix is already in the list,
    /// which the DNS page shows as a warning rather than as a failed command.
    DuplicateTld,
    Io,
    Internal,
}

/// The single error type crossing the IPC boundary. `message` and `hint` are for the user and carry
/// both languages (`msg!`); `details` is technical and may be the raw output of a program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct AppError {
    pub kind: ErrorKind,
    pub message: Text,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Text>,
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(kind: ErrorKind, message: impl Into<Text>) -> Self {
        Self {
            kind,
            message: message.into(),
            hint: None,
            details: None,
        }
    }
    pub fn hint(mut self, hint: impl Into<Text>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    pub fn details(mut self, details: impl Into<Text>) -> Self {
        self.details = Some(details.into());
        self
    }
    pub fn invalid(message: impl Into<Text>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }
    pub fn not_found(message: impl Into<Text>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }
    pub fn internal(message: impl Into<Text>) -> Self {
        Self::new(ErrorKind::Internal, message)
    }
    pub fn not_configured() -> Self {
        Self::new(
            ErrorKind::NotConfigured,
            msg!("StackPort henüz kurulmadı", "StackPort is not set up yet"),
        )
        .hint(msg!(
            "Önce kurulum sihirbazını tamamla",
            "Finish the setup wizard first"
        ))
    }
    /// `context` is the message for the user; the OS error text goes to `details`.
    pub fn io(context: impl Into<Text>, err: std::io::Error) -> Self {
        let kind = match err.kind() {
            std::io::ErrorKind::NotFound => ErrorKind::NotFound,
            std::io::ErrorKind::PermissionDenied => ErrorKind::PermissionDenied,
            _ => ErrorKind::Io,
        };
        Self::new(kind, context).details(err.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        Self::io(
            msg!("Dosya işlemi başarısız", "The file operation failed"),
            err,
        )
    }
}
impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        Self::internal(msg!("JSON işlenemedi", "The JSON could not be processed"))
            .details(err.to_string())
    }
}
impl From<minijinja::Error> for AppError {
    fn from(err: minijinja::Error) -> Self {
        Self::internal(msg!(
            "Şablon işlenemedi",
            "The template could not be processed"
        ))
        .details(err.to_string())
    }
}
impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        Self::new(
            ErrorKind::DownloadFailed,
            msg!("İndirme başarısız", "The download failed"),
        )
        .details(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_kind_message_and_optional_hint() {
        let e = AppError::new(ErrorKind::PortInUse, "80 portu kullanımda").hint("nginx'i durdur");
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["kind"], "portInUse");
        assert_eq!(v["message"], "80 portu kullanımda");
        assert_eq!(v["hint"], "nginx'i durdur");
        assert!(v.get("details").is_none());
    }

    /// `ErrorKind` and `src/types/errors.ts` are a hand-kept mirror, so the wire names the
    /// frontend switches on are pinned here: a typo on either side is otherwise only found by
    /// a toast that never appears (review fix round 1, M6).
    #[test]
    fn the_wire_name_of_every_kind_is_its_camel_case_spelling() {
        for (kind, wire) in [
            (ErrorKind::DiskFull, "diskFull"),
            (ErrorKind::DuplicateTld, "duplicateTld"),
            (ErrorKind::AdminCancelled, "adminCancelled"),
            (ErrorKind::NotConfigured, "notConfigured"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), wire);
        }
    }

    #[test]
    fn io_keeps_the_turkish_context_as_message_and_the_os_text_as_details() {
        let e = AppError::io(
            "Okunamadı: /x",
            std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"),
        );
        assert_eq!(e.message, "Okunamadı: /x");
        assert_eq!(e.details.as_deref(), Some("no such file"));
        assert_eq!(e.kind, ErrorKind::NotFound);
    }

    #[test]
    fn conversions_keep_a_turkish_message_with_technical_details() {
        let json: AppError = serde_json::from_str::<u32>("{").unwrap_err().into();
        assert_eq!(json.message, "JSON işlenemedi");
        assert!(json.details.is_some_and(|d| !d.is_empty()));
        let template: AppError = minijinja::Environment::new()
            .render_str("{{ 1 +", ())
            .unwrap_err()
            .into();
        assert_eq!(template.message, "Şablon işlenemedi");
        assert!(template.details.is_some_and(|d| !d.is_empty()));
    }

    #[test]
    fn maps_io_error_kinds() {
        let denied: AppError =
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "x").into();
        assert_eq!(denied.kind, ErrorKind::PermissionDenied);
        let missing: AppError = std::io::Error::new(std::io::ErrorKind::NotFound, "x").into();
        assert_eq!(missing.kind, ErrorKind::NotFound);
        let other: AppError = std::io::Error::other("x").into();
        assert_eq!(other.kind, ErrorKind::Io);
    }

    #[test]
    fn display_is_the_message() {
        let e = AppError::invalid("geçersiz");
        assert_eq!(e.to_string(), "geçersiz");
    }
}
