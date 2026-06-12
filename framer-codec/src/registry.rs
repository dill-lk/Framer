//! Codec discovery: map a [`CodecId`] + params to a decoder/encoder.
//!
//! Today only the native rawvideo codec is registered. As FFI codecs land
//! (libx264, dav1d, …) they register here behind the same traits, and the
//! registry can prefer native implementations with FFI as a fallback.

use framer_format::CodecId;
use framer_util::{FramerError, Result};

use crate::native::{PcmDecoder, PcmEncoder, RawVideoDecoder, RawVideoEncoder};
use crate::traits::{CodecParams, Decoder, Encoder};

/// Create a decoder for the given parameters, or error if unsupported.
pub fn make_decoder(params: &CodecParams) -> Result<Box<dyn Decoder>> {
    match params.codec {
        CodecId::RawVideo => make_rawvideo_decoder(params),
        CodecId::Pcm => make_pcm_decoder(params),
        other => Err(FramerError::unsupported(format!(
            "no decoder registered for {other:?} (native codecs: rawvideo, pcm; FFI pending)"
        ))),
    }
}

/// Create a native PCM decoder.
pub fn make_pcm_decoder(params: &CodecParams) -> Result<Box<dyn Decoder>> {
    let format = params
        .sample_format
        .ok_or_else(|| FramerError::invalid_argument("pcm decoder needs sample_format"))?;
    if params.sample_rate == 0 || params.channels == 0 {
        return Err(FramerError::invalid_argument(
            "pcm decoder needs non-zero sample_rate and channels",
        ));
    }
    Ok(Box::new(PcmDecoder::new(
        format,
        framer_util::ChannelLayout::default_for(params.channels),
        params.sample_rate,
        params.time_base,
    )))
}

/// Create a native PCM encoder.
pub fn make_pcm_encoder(stream_idx: u32) -> Box<dyn Encoder> {
    Box::new(PcmEncoder::new(stream_idx))
}

/// Create a decoder for raw (uncompressed) video.
pub fn make_rawvideo_decoder(params: &CodecParams) -> Result<Box<dyn Decoder>> {
    let format = params
        .pixel_format
        .ok_or_else(|| FramerError::invalid_argument("rawvideo decoder needs pixel_format"))?;
    if params.width == 0 || params.height == 0 {
        return Err(FramerError::invalid_argument(
            "rawvideo decoder needs non-zero width/height",
        ));
    }
    Ok(Box::new(RawVideoDecoder::new(
        format,
        params.width,
        params.height,
        params.time_base,
    )))
}

/// Create a rawvideo encoder writing packets tagged with `stream_idx`.
pub fn make_rawvideo_encoder(stream_idx: u32) -> Box<dyn Encoder> {
    Box::new(RawVideoEncoder::new(stream_idx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use framer_util::PixelFormat;

    #[test]
    fn unsupported_codec_errors_clearly() {
        let p = CodecParams {
            codec: CodecId::H264,
            ..Default::default()
        };
        match make_decoder(&p) {
            Err(err) => assert!(format!("{err}").contains("H264")),
            Ok(_) => panic!("expected unsupported error"),
        }
    }

    #[test]
    fn rawvideo_decoder_builds() {
        let p = CodecParams {
            width: 16,
            height: 16,
            pixel_format: Some(PixelFormat::Yuv420p),
            ..Default::default()
        };
        assert!(make_rawvideo_decoder(&p).is_ok());
    }

    #[test]
    fn rawvideo_decoder_needs_format() {
        let p = CodecParams {
            width: 16,
            height: 16,
            ..Default::default()
        };
        assert!(make_rawvideo_decoder(&p).is_err());
    }
}
