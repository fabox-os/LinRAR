//! Compression methods and pre-filters, as offered by 7-Zip.
use sevenz_rust2::encoder_options::{
    Bzip2Options, BrotliOptions, DeflateOptions, DeltaOptions, Lz4Options, Lzma2Options, LzmaOptions,
    PpmdOptions, ZstandardOptions,
};
use sevenz_rust2::{EncoderConfiguration, EncoderMethod};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method { Lzma2, Lzma, Ppmd, Bzip2, Deflate, Deflate64, Zstd, Brotli, Lz4, Copy }

impl Method {
    /// Every method 7-Zip's 7z writer offers that this engine can encode.
    pub const SEVEN_Z: [Method; 10] = [
        Method::Lzma2, Method::Lzma, Method::Ppmd, Method::Bzip2, Method::Deflate, Method::Deflate64,
        Method::Zstd, Method::Brotli, Method::Lz4, Method::Copy,
    ];
    /// Methods zip can write with this engine (the zip crate cannot encode LZMA).
    pub const ZIP: [Method; 4] = [Method::Deflate, Method::Bzip2, Method::Zstd, Method::Ppmd];

    pub fn name(self) -> &'static str {
        match self {
            Method::Lzma2 => "LZMA2",
            Method::Lzma => "LZMA",
            Method::Ppmd => "PPMd",
            Method::Bzip2 => "BZip2",
            Method::Deflate => "Deflate",
            Method::Deflate64 => "Deflate64",
            Method::Zstd => "Zstandard",
            Method::Brotli => "Brotli",
            Method::Lz4 => "LZ4",
            Method::Copy => "Copy (store)",
        }
    }

    /// Build the 7z coder for this method at a 0..=9 level.
    pub fn sevenz(self, level: u32) -> EncoderConfiguration {
        let l = level.clamp(1, 9);
        match self {
            Method::Lzma2 => Lzma2Options::from_level(l).into(),
            Method::Lzma => LzmaOptions::from_level(l).into(),
            Method::Ppmd => PpmdOptions::from_level(l).into(),
            Method::Bzip2 => Bzip2Options::from_level(l).into(),
            Method::Deflate => DeflateOptions::from_level(l).into(),
            Method::Deflate64 => DeflateOptions::from_level(l).into_deflate64(),
            Method::Zstd => ZstandardOptions::from_level(l.max(1) * 2 - 1).into(),
            Method::Brotli => BrotliOptions::from_quality_window(l, 22).into(),
            Method::Lz4 => Lz4Options::default().into(),
            Method::Copy => EncoderMethod::COPY.into(),
        }
    }
}

/// Pre-processing filters applied before the main coder (7-Zip's "Filter" option).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter { None, Delta(u32), Bcj2, BcjX86, BcjArm, BcjArmThumb, BcjArm64, BcjPpc, BcjIa64, BcjSparc, BcjRiscv }

impl Filter {
    pub const ALL: [Filter; 11] = [
        Filter::None, Filter::Delta(1), Filter::Bcj2, Filter::BcjX86, Filter::BcjArm, Filter::BcjArmThumb, Filter::BcjArm64,
        Filter::BcjPpc, Filter::BcjIa64, Filter::BcjSparc, Filter::BcjRiscv,
    ];
    pub fn name(self) -> String {
        match self {
            Filter::None => "None".into(),
            Filter::Delta(d) => format!("Delta:{d}"),
            Filter::Bcj2 => "BCJ2 (x86, four streams)".into(),
            Filter::BcjX86 => "BCJ (x86)".into(),
            Filter::BcjArm => "BCJ (ARM)".into(),
            Filter::BcjArmThumb => "BCJ (ARM Thumb)".into(),
            Filter::BcjArm64 => "BCJ (ARM64)".into(),
            Filter::BcjPpc => "BCJ (PowerPC)".into(),
            Filter::BcjIa64 => "BCJ (IA-64)".into(),
            Filter::BcjSparc => "BCJ (SPARC)".into(),
            Filter::BcjRiscv => "BCJ (RISC-V)".into(),
        }
    }
    pub fn sevenz(self) -> Option<EncoderConfiguration> {
        Some(match self {
            Filter::None => return None,
            Filter::Delta(d) => DeltaOptions::from_distance(d.clamp(1, 256)).into(),
            Filter::Bcj2 => EncoderMethod::BCJ2_FILTER.into(),
            Filter::BcjX86 => EncoderMethod::BCJ_X86_FILTER.into(),
            Filter::BcjArm => EncoderMethod::BCJ_ARM_FILTER.into(),
            Filter::BcjArmThumb => EncoderMethod::BCJ_ARM_THUMB_FILTER.into(),
            Filter::BcjArm64 => EncoderMethod::BCJ_ARM64_FILTER.into(),
            Filter::BcjPpc => EncoderMethod::BCJ_PPC_FILTER.into(),
            Filter::BcjIa64 => EncoderMethod::BCJ_IA64_FILTER.into(),
            Filter::BcjSparc => EncoderMethod::BCJ_SPARC_FILTER.into(),
            Filter::BcjRiscv => EncoderMethod::BCJ_RISCV_FILTER.into(),
        })
    }
}
