//! LinRAR engine, shared by the GUI and the `linrar-cli` command line tool.
pub mod archive;
pub mod bench;
pub mod cli;
#[cfg(test)]
mod compat;
pub mod disk;
pub mod extra;
pub mod hash;
pub mod lzw;
pub mod methods;
pub mod misc;
pub mod parts;
pub mod place;
pub mod udf;
pub mod update;
pub mod util;
pub mod vdisk;
pub mod wim;
