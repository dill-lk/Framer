# 🎬 FRAMER

[![CI](https://github.com/dill-lk/framer/actions/workflows/ci.yml/badge.svg)](https://github.com/dill-lk/framer/actions/workflows/ci.yml)
[![Release](https://github.com/dill-lk/framer/actions/workflows/release.yml/badge.svg)](https://github.com/dill-lk/framer/actions/workflows/release.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A pure-Rust, memory-safe, lock-free media engine — the successor to FFmpeg's core.

> **Status:** Phase 0 + Phase 1 backbone implemented and tested.
> See [`docs/ROADMAP.md`](docs/ROADMAP.md) for the full feature checklist and
> [`docs/BLUEPRINT.md`](docs/BLUEPRINT.md) for the architecture.

## Workspace crates

| Crate | Role | Status |
|-------|------|--------|
| `framer-util` | Errors, `Rational` time, `AlignedBuf`, pixel/sample/color formats, CPU detection | ✅ implemented |
| `framer-core` | Zero-copy `VideoFrame`/`AudioFrame`, `Packet`, `BufferPool`, graph executor, `ClockSync` | ✅ implemented |
| `framer-format` | MP4/WAV/MKV demux, MP4/WAV mux | 🚧 MP4+WAV+WebM |
| `framer-codec` | Decoder/Encoder traits + native codecs (rawvideo) | 🚧 traits + rawvideo |
| `framer-filter` | scale/crop/overlay + SIMD | 🚧 bilinear scale |
| `framer-cli` | `framer` binary (ffmpeg-style UX) | 🚧 `framer probe` working |

## What works today

- **Zero-copy frames**: `VideoFrame` shares one `Arc<AlignedBuf>` with per-plane
  `(offset, stride)` descriptors and copy-on-write mutation. No fixed-size arrays,
  correct row strides, SIMD-aligned.
- **Bounded, backpressured pipeline**: `Source → Transform* → Sink` nodes each run
  on their own thread, connected by bounded `crossbeam` channels. EOF is drained
  through every stage so trailing decoder/encoder output is never lost.
- **Buffer pool**: recycles allocations to keep the hot path allocation-free.
- **Clock sync**: `ClockSync` decides Present / Wait / Drop / Duplicate per frame.
- **Exact time math**: `Rational` with 128-bit-safe rescaling, value equality.
- **Pure-Rust MP4 demuxer**: a bounds-checked ISO-BMFF box parser that walks
  `moov → trak → mdia → minf → stbl`, resolves every sample's offset/size/dts
  from the sample tables (`stts/stsc/stsz/stco/co64/stss`), and emits `Packet`s in
  interleaved decode order. Malformed input returns errors — never panics.
  Extracts codec extradata (`avcC`/`esds`) and audio/video parameters.
- **`framer probe` CLI**: an ffprobe-style inspector. Point it at an MP4 and get
  streams, codec, resolution, duration, and packet counts in text or JSON.
- **Pure-Rust MP4 muxer**: writes a complete, demuxable MP4 (`ftyp`/`mdat`/`moov`
  with regenerated sample tables). Powers `framer remux` (stream copy / `-c copy`).
  A round-trip test proves demux → mux → demux is lossless.
- **Matroska / WebM demuxer**: a pure-Rust EBML parser (VINT-decoded, bounds-
  checked) that reads `Segment → Tracks → Cluster` and emits block frames.
  `framer probe file.webm` works.
- **Audio path**: a native **PCM codec** + a pure-Rust **WAV (RIFF) demuxer/muxer**.
  The full audio pipeline (WAV → decode → encode → WAV) is sample-accurate
  lossless, and `framer probe` reads WAV files.
- **Codec layer**: `Decoder`/`Encoder` traits (send/receive model, FFI-ready) and
  a native rawvideo codec. The first **full pipeline** runs through the executor:
  `Source → decode → Sink`, multi-threaded and backpressured (see
  `framer-codec/tests/pipeline_e2e.rs`).
- **Bilinear scale filter**: per-plane bilinear resize (correct for YUV chroma +
  strides), SIMD-ready kernel.
- **SIMD with runtime dispatch**: an AVX2/AVX-512 alpha-blend kernel (used by the
  `fade` filter) that auto-detects the CPU and falls back to scalar — **bit-exact**
  with the scalar reference. Benchmarked at **~1.5× scalar** (9.3 vs 6.1 GiB/s on
  a 1080p plane). Run `cargo bench -p framer-filter`.
- **Full transcode pipeline**: `framer transcode -i in.mp4 out.mp4 --vf scale=W:H`
  runs demux → decode → scale → encode → mux end-to-end (rawvideo today; the
  pipeline is codec-agnostic for when FFI/native decoders land).

## Try it

```bash
cargo run -p framer-cli -- probe sample.mp4 --count-packets
cargo run -p framer-cli -- probe sample.mp4 --format json
cargo run -p framer-cli -- remux sample.mp4 out.mp4   # -c copy fast path

# full pipeline (rawvideo): demux -> decode -> filter chain -> encode -> mux
cargo run -p framer-cli -- transcode -i raw.mp4 out.mp4 --vf "scale=16:16,crop=8:8:0:0"
```

## CI / Releases

GitHub Actions are configured under `.github/workflows/`:

- **`ci.yml`** — on every push/PR: `fmt --check`, `clippy -D warnings`, build + test
  across Linux/macOS/Windows (stable, beta, and the MSRV), plus a docs build.
- **`release.yml`** — on a `v*.*.*` tag: cross-compiles the `framer` binary for 6
  targets (Linux gnu/musl/aarch64, macOS x86_64/arm64, Windows), packages them
  with checksums, and publishes a GitHub Release.
- **`tag-release.yml`** — manual dispatch to bump the version and push a tag
  (which triggers `release.yml`).
- **`dependabot.yml`** — weekly dependency + action updates.

Cut a release locally:

```bash
git tag v0.1.0 && git push origin v0.1.0   # triggers the release build
```

Example output:

```
Input: sample.mp4
  Container : MP4 / ISO-BMFF
  Size      : 604 B (604 bytes)
  Streams   : 1

  Stream #0 [video]
    Codec     : h264
    Time base : 1/1000
    Duration  : 1.536 s (1536 tb units)
    Resolution: 320x240
    Extradata : 6 bytes
    Packets   : 3
```

## Build & test

```bash
cd framer
cargo build      # clean, zero warnings
cargo test       # 91 tests passing (MP4/WAV/WebM demux, video + audio e2e)
cargo clippy --all-targets  # zero lints
cargo run -p framer-cli -- probe sample.mp4
```

## License

MIT OR Apache-2.0. ⚠️ Note: any future FFI codec wrappers (libx264, fdk-aac, …)
carry their own licenses — see the license-audit item in the roadmap.
