use std::{fmt, io};

/// Errors produced by pixelift.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Image(image::ImageError),
    GifDecode(gif::DecodingError),
    GifEncode(gif::EncodingError),
    /// The request cannot be fulfilled (bad size, unsupported combination, ...).
    Invalid(String),
}

impl Error {
    pub(crate) fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Image(e) => write!(f, "{e}"),
            Error::GifDecode(e) => write!(f, "GIF decoding failed: {e}"),
            Error::GifEncode(e) => write!(f, "GIF encoding failed: {e}"),
            Error::Invalid(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Image(e)
    }
}

impl From<gif::DecodingError> for Error {
    fn from(e: gif::DecodingError) -> Self {
        Error::GifDecode(e)
    }
}

impl From<gif::EncodingError> for Error {
    fn from(e: gif::EncodingError) -> Self {
        Error::GifEncode(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
