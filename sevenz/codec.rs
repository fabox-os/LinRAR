// Changed by LinRAR from sevenz-rust2 0.29.0; see README.md in this folder.
#[cfg(feature = "brotli")]
pub mod brotli;
#[cfg(feature = "lz4")]
pub mod lz4;
#[cfg(feature = "zstd")]
pub mod zstd;
#[cfg(feature = "deflate")]
pub mod deflate64;
