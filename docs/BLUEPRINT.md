# FRAMER — Design Blueprint (v0.1)

> A pure-Rust core engine for media demux → decode → filter → encode → mux.
> Goal: be the safe, concurrent, embeddable successor to FFmpeg's `libav*`.

This is a **design document only**. No production code yet. Once you approve it,
you'll pick one component and I'll build a real, compiling crate for it.

---

## 0. Mission & Honest Scope

**Mission:** Replace FFmpeg's *core libraries* (`libavformat`, `libavcodec`,
`libavfilter`, `libavutil`, `libswscale`, `libswresample`) with a memory-safe,
lock-free, zero-copy Rust engine.

**Reality:** FFmpeg is ~10M lines and 25 years of edge cases. A *full* rewrite is
multi-team, multi-year. So the blueprint is split into two layers:

1. **The architecture** — designed to eventually host *everything*.
2. **The first vertical slice** — `MP4 → H.264 → (scale) → H.264 → MP4` + AAC audio.
   This is what proves the architecture works end-to-end.

The trick legends use: **design the whole cathedral, lay one perfect stone.**

---

## 1. Corrected Foundations (read this before any code)

Three things in the original sketch will sink the project. Fixed here:

### 1.1 Frames are NOT fixed-size arrays
A `[u8; 1920*1080]` frame:
- hardcodes one resolution (no 4K, no 720p, no odd sizes),
- is ~3 MB copied on every construction,
- can't represent the **stride/linesize** that real decoders emit.

**Correct frame model:** one reference-counted backing buffer + per-plane
descriptors (offset, stride). Sharing a frame = cloning an `Arc`, not bytes.

```rust
pub struct VideoFrame {
    buf: Arc<AlignedBuf>,        // refcounted, 32/64-byte aligned for SIMD
    planes: SmallVec<[Plane; 4]>,// Y,U,V (or RGBA, etc.)
    format: PixelFormat,
    width: u32,
    height: u32,
    pts: i64,                    // in stream time_base units
    time_base: Rational,
}

pub struct Plane { offset: usize, stride: usize } // stride >= width*bpp, row-aligned
```

`stride` is non-negotiable. Decoders align each row; `width != stride`.

### 1.2 Channels must be BOUNDED (backpressure)
`unbounded` lets a fast decoder run ahead of a slow encoder until you OOM.
Use **bounded** `crossbeam` channels so the slow stage throttles the fast one.

```rust
let (tx, rx) = crossbeam_channel::bounded::<Packet>(capacity); // e.g. 8–32
```

### 1.3 `bytemuck::Pod` is for raw pixel bytes, not whole frames
You can't `Pod`-derive a struct holding `pts`, `format`, an `Arc`, etc.
Use `bytemuck` only to reinterpret the **byte slices** of pixel/sample data
(e.g. `&[u8]` ↔ `&[i16]` for audio), never for the frame container.

---

## 2. Architecture Overview

```text
                 ┌─────────── Pipeline Graph (DAG) ───────────┐
 file/socket ──► │ Demuxer ─► Decoder ─► Filter… ─► Encoder ─► │ ──► file/socket
                 │   (Source)  (Transform) (Transform) (Sink)  │
                 └────────────────────────────────────────────┘
        bounded channels between every stage  ·  Arc-shared frames  ·  workers via rayon
```

Everything is a **node** with typed input/output ports. The executor schedules
nodes, moves `Packet`/`Frame` between them over bounded channels, and applies
backpressure automatically.

### Crate layout (workspace)

```text
framer/
├── framer-util       # Rational, error types, AlignedBuf, time_base math, logging
├── framer-core       # Frame/Packet, pipeline graph executor, buffer pools, clock sync
├── framer-format     # demux/mux registry + MP4/MKV/TS (was "containers")
├── framer-codec      # codec registry + FFI wrappers now, native codecs later
├── framer-filter     # filter graph + scale/crop/overlay/resample (SIMD inside)
├── framer-sdk        # ergonomic high-level API for embedding (the "framer-rs" lib)
└── framer-cli        # the `framer` binary (ffmpeg-style UX, clap)
```

> Renamed from your sketch: `core/`→`framer-core`, `containers/`→`framer-format`,
> etc., because Cargo crate names can't collide and `-` prefixes group them.

---

## 3. Core Data Types (`framer-util` + `framer-core`)

### 3.1 Time
```rust
#[derive(Clone, Copy)] pub struct Rational { pub num: i64, pub den: i64 }
// Always store pts/dts as i64 in a stream's time_base. Convert only at boundaries.
```
Rule: **never** store time as `f64` inside the pipeline (drift + rounding). Convert
to seconds only for display/sync decisions.

### 3.2 Packet (compressed) vs Frame (raw)
```rust
pub struct Packet { data: Bytes, pts: i64, dts: i64, stream_idx: u32, key: bool, tb: Rational }
pub enum Frame { Video(VideoFrame), Audio(AudioFrame) }
```

### 3.3 AudioFrame
```rust
pub struct AudioFrame {
    buf: Arc<AlignedBuf>,
    format: SampleFormat,   // s16, f32, planar vs interleaved
    channels: u16,
    sample_rate: u32,
    samples: usize,         // per channel
    pts: i64, time_base: Rational,
}
```

### 3.4 Buffer pool (no hot-path allocations)
A `FramePool` hands out recycled `AlignedBuf`s. When the last `Arc` drops, the
buffer returns to the pool instead of being freed. This kills allocator churn on
the hot path — the single biggest perf win after zero-copy.

---

## 4. The Pipeline Graph (`framer-core/graph.rs`)

### 4.1 Node trait
```rust
pub trait Node: Send {
    fn process(&mut self, ctx: &mut NodeCtx) -> Result<Status, Error>;
}
pub enum Status { Produced, NeedInput, Eof }
```
Three node shapes:
- **Source** (demuxer, capture): produces packets/frames.
- **Transform** (decoder, filter, encoder): consumes → produces.
- **Sink** (muxer, file/socket writer): consumes.

### 4.2 Execution model
- Each node runs on its own worker (or a rayon task).
- Edges = bounded channels. Backpressure is automatic: a full channel blocks the
  upstream `send`, which throttles the faster stage.
- EOF is a propagated sentinel, flushed stage by stage (decoders/encoders must be
  *drained* on EOF — a real FFmpeg gotcha).

### 4.3 Why not one big loop?
Per-node workers + bounded channels give you concurrency, backpressure, and
isolation for free, and map cleanly onto multi-core. This is the part Rust makes
genuinely *better* than the FFmpeg C model.

---

## 5. PTS/DTS Sync & Clock Drift (`framer-core/sync.rs`)

A/V drift is the hardest real-world problem. Design:
- Master clock = audio (most apps) or external/wall clock for live.
- For each video frame, compare its presentation time to the master clock:
  - too early → wait; too late by < threshold → present now;
  - too late by > threshold → **drop**; far ahead with a gap → **duplicate**.
- All comparisons happen in a single time domain converted from `time_base`.

```rust
pub struct ClockSync { master_ns: i64, drift_threshold_ns: i64 }
// decide_video(pts_ns) -> Present | Drop | Duplicate | Wait(dur)
```

---

## 6. Codec Strategy (`framer-codec`) — the pragmatic part

**Do NOT write H.264/AV1 from scratch on day one.** Phased:

| Phase | Codecs | How |
|------|--------|-----|
| 1 | H.264, AAC, Opus, AV1 | **FFI** to libx264/libaom/fdk/openh264/libopus, wrapped in safe Rust traits |
| 2 | PCM, rawvideo, FLAC | **Native Rust** (simple, great learning, no deps) |
| 3 | Opus, then H.264 *decoder* | Native Rust, SIMD IDCT/MC — multi-year |

Trait the codec so native and FFI are interchangeable:
```rust
pub trait Decoder: Send {
    fn send_packet(&mut self, p: &Packet) -> Result<(), Error>;
    fn receive_frame(&mut self) -> Result<Option<Frame>, Error>;
    fn flush(&mut self);
}
pub trait Encoder: Send { /* mirror */ }
```
A `registry` discovers decoders/encoders by codec id (native first, FFI fallback).

---

## 7. Containers (`framer-format`)

Native Rust parsers, narrow first:
- **MP4 / ISO-BMFF** first (ftyp, moov→trak→mdia→minf→stbl: stsd/stts/stsc/stsz/stco).
  Most of the internet is MP4. Parse with `nom`/`deku` or hand-rolled cursor.
- **MKV/WebM** (EBML) second.
- **MPEG-TS** for streaming third.

```rust
pub trait Demuxer: Send {
    fn streams(&self) -> &[StreamInfo];
    fn next_packet(&mut self) -> Result<Option<Packet>, Error>;
    fn seek(&mut self, ts: i64, stream: u32) -> Result<(), Error>;
}
pub trait Muxer: Send { /* write_header / write_packet / finish */ }
```

---

## 8. Filters & SIMD (`framer-filter`)

- A filter is a `Node` over `Frame`s; a filter graph is a sub-DAG.
- v1 filters: `scale` (bilinear), `crop`, `overlay`, `format` convert; audio
  `aresample`, `amix`.
- SIMD via `std::simd` (portable_simd) or `wide`, with **runtime dispatch**
  (detect AVX2/NEON at startup, pick the kernel). Parallelize across rows with
  `rayon` — but mind that scaling reads neighboring rows, so tile carefully.

---

## 9. SDK & CLI

- **`framer-sdk`**: builder API — `Transcoder::new().input(..).video_codec(..).filter("scale=1280:720").output(..).run()`.
- **`framer-cli`**: clap-based, ffmpeg-flavored flags (`-i`, `-vf`, `-c:v`, `-b:v`)
  but with sane defaults, real progress bars, and human error messages.

---

## 10. Testing & Proof

- **Golden files**: decode known inputs, compare frame hashes / PSNR vs FFmpeg.
- **Fuzzing**: `cargo-fuzz` on every demuxer (this is where Rust crushes C —
  malformed MP4 = panic-free, not RCE).
- **Benchmarks**: `criterion`, head-to-head vs FFmpeg. Numbers win arguments.
- **Compliance**: conformance vectors for each codec/container.

---

## 11. First Vertical Slice (what "done" looks like for v0.1)

```
framer -i in.mp4 -vf scale=1280:720 -c:v libx264 -c:a copy out.mp4
```
Path exercised: MP4 demux → H.264 decode (FFI) → scale filter (native+SIMD) →
H.264 encode (FFI) → MP4 mux, with AAC audio passed through, A/V sync verified,
zero hot-path allocs, all stages on separate workers with backpressure.

Hit that, and you have a real, honest "FFmpeg-core successor" prototype.

---

## 12. Build Order (recommended)

1. `framer-util` + `framer-core` Frame/Packet + buffer pool   ← the backbone
2. Pipeline graph executor (bounded channels, EOF flush)
3. MP4 **demuxer** (native) — first real I/O
4. FFI H.264 decoder + encoder wrappers
5. `scale` filter (+ SIMD)
6. MP4 **muxer** (native)
7. CLI + SDK glue → run the vertical slice
8. Sync engine, benchmarks, fuzzing

---

## 13. Open Decisions (for you)
- Backing buffer type: `Vec<u8>` + custom pool, `bytes::Bytes`, or `Arc<[u8]>`?
- SIMD: `std::simd` (nightly-ish, portable) vs `wide` (stable)?
- FFI: `ffmpeg-sys-next` (huge, gives everything) vs thin per-lib bindings
  (libx264/libopus only — smaller, truer to "not FFmpeg")?
- MSRV / nightly tolerance?

Answer these and I'll start building component #1.
```
