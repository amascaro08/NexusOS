//! Crate-wide error type.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Api(#[from] nexus_xbox::Error),
    #[error(transparent)]
    Transport(#[from] nexus_webrtc::Error),
    #[error(transparent)]
    Media(#[from] nexus_media::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;
