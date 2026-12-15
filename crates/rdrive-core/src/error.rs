use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum RdriveError {
    #[error("{0}")]
    Message(String),
    #[error("Falha ao executar rclone: {0}")]
    Rclone(String),
    #[error("Operação cancelada")]
    Cancelled,
}

impl RdriveError {
    pub fn msg(s: impl Into<String>) -> Self {
        Self::Message(s.into())
    }
}

impl From<String> for RdriveError {
    fn from(value: String) -> Self {
        Self::Message(value)
    }
}

impl From<&str> for RdriveError {
    fn from(value: &str) -> Self {
        Self::Message(value.to_string())
    }
}

impl From<std::io::Error> for RdriveError {
    fn from(value: std::io::Error) -> Self {
        Self::Message(value.to_string())
    }
}

pub type RdriveResult<T> = Result<T, RdriveError>;
