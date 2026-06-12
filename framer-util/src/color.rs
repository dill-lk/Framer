//! Color metadata so the pipeline is HDR/wide-gamut ready from day one.

/// Color primaries (gamut). Values mirror ITU-T H.273 / ISO codes loosely.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPrimaries {
    #[default]
    Unspecified,
    /// BT.709 (HD).
    Bt709,
    /// BT.601 (SD, 525-line).
    Bt601,
    /// BT.2020 (UHD / wide gamut).
    Bt2020,
}

/// Transfer characteristics (gamma / EOTF).
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransferCharacteristic {
    #[default]
    Unspecified,
    Bt709,
    /// SMPTE ST 2084 (PQ) — HDR10.
    SmpteSt2084Pq,
    /// Hybrid Log-Gamma — HLG HDR.
    AribStdB67Hlg,
    /// sRGB.
    Srgb,
}

/// YUV↔RGB conversion matrix.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMatrix {
    #[default]
    Unspecified,
    Bt709,
    Bt601,
    Bt2020Ncl,
}

/// Sample value range.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorRange {
    #[default]
    Unspecified,
    /// Limited / "TV" range (e.g. luma 16..235 for 8-bit).
    Limited,
    /// Full / "PC" range (0..255 for 8-bit).
    Full,
}

/// Bundle of color metadata attached to a video frame/stream.
#[derive(Debug, Clone, Copy, Default)]
pub struct ColorInfo {
    /// Color primaries (gamut).
    pub primaries: ColorPrimaries,
    /// Transfer characteristic (gamma/EOTF).
    pub transfer: TransferCharacteristic,
    /// YUV↔RGB matrix.
    pub matrix: ColorMatrix,
    /// Sample value range (limited/full).
    pub range: ColorRange,
}

impl ColorInfo {
    /// A sensible default for SDR HD content (BT.709, limited range).
    pub fn bt709_sdr() -> Self {
        ColorInfo {
            primaries: ColorPrimaries::Bt709,
            transfer: TransferCharacteristic::Bt709,
            matrix: ColorMatrix::Bt709,
            range: ColorRange::Limited,
        }
    }

    /// True if this looks like HDR (PQ or HLG transfer).
    pub fn is_hdr(&self) -> bool {
        matches!(
            self.transfer,
            TransferCharacteristic::SmpteSt2084Pq | TransferCharacteristic::AribStdB67Hlg
        )
    }
}
