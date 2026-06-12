# 🎬 FRAMER — Full Feature Roadmap to FFmpeg Parity

> A pure-Rust, memory-safe, lock-free media engine.
> Tick each box `[x]` as you complete it. This is the **real** list — everything
> FFmpeg's core does, grouped so you always know the next stone to lay.

**Legend:** `[ ]` todo · `[~]` in progress · `[x]` done
**Priority tags:** 🔴 must-have (v1.0) · 🟡 important · 🟢 nice-to-have · 🔵 long-haul (multi-year)

---

## 📊 Progress Snapshot (update by hand)

- **Phase 0 — Foundations:** 10 / 12 ✅
- **Phase 1 — Pipeline Core:** 17 / 18 ✅
- **Phase 2 — Containers:** 16 / 30 🚧 (MP4, WAV, Matroska/WebM demux)
- **Phase 3 — Codecs (FFI):** 3 / 16 🚧 (traits + registry)
- **Phase 4 — Filters & SIMD:** 7 / 28 🚧 (scale, crop, fade, chains, SIMD+dispatch)
- **Phase 5 — Native Codecs:** 2 / 22 🚧 (rawvideo, PCM)
- **Phase 6 — CLI & SDK:** 6 / 24 🚧 (probe + remux + transcode)
- **Phase 7 — Streaming & Protocols:** 0 / 18
- **Phase 8 — Hardware Accel:** 0 / 12
- **Phase 9 — Bindings & Ecosystem:** 0 / 14
- **Phase 10 — Quality, Testing, Release:** 3 / 20 🚧 (CI + tests)

---

# PHASE 0 — Foundations (`framer-util`) 🔴

The boring bedrock. Get this wrong and everything above wobbles.

- [x] Workspace `Cargo.toml` (resolver = "2", shared `[workspace.dependencies]`)
- [x] Error type system (`thiserror`-based `FramerError`, per-domain sub-errors)
- [x] `Rational` type (num/den, reduce, rescale, mul/add, i64-safe)
- [x] Time-base conversion helpers (pts ↔ seconds, rescale between time bases)
- [x] `AlignedBuf` — 32/64-byte aligned heap buffer for SIMD
- [ ] Logging/tracing setup (`tracing` + spans per pipeline stage)
- [~] Feature-flag scheme (`ffi`, `simd`, `wasm`, per-codec, per-container)
- [x] CPU feature detection (AVX2/AVX-512/NEON runtime dispatch util)
- [x] `PixelFormat` enum (yuv420p, yuv422p, yuv444p, nv12, rgb24, rgba, gray, …)
- [x] `SampleFormat` enum (u8/s16/s32/f32/f64, planar vs interleaved)
- [x] Channel layout type (mono, stereo, 5.1, 7.1, custom masks)
- [x] Color metadata (primaries, transfer, matrix, range — HDR-ready)

---

# PHASE 1 — Pipeline Core (`framer-core`) 🔴

The engine. Zero-copy frames + lock-free graph executor.

### Frames & Packets
- [x] `VideoFrame` (Arc-backed buf, per-plane offset+stride, format, w/h, pts, tb)
- [x] `AudioFrame` (Arc-backed buf, sample fmt, channels, rate, nb_samples, pts)
- [x] `Packet` (compressed: `Bytes`, pts/dts, stream idx, keyframe flag, time_base)
- [x] `Frame` enum unifying Video/Audio + side data
- [~] Frame metadata / side-data map (rotation, SEI, A53 captions, etc.)

### Memory
- [x] `FramePool` — recycled buffers, return-on-drop, no hot-path alloc
- [x] Buffer reference counting + copy-on-write for safe sharing
- [x] Zero-copy plane views (sub-slice without copying)

### Graph executor
- [x] `Node` trait (Source / Transform / Sink shapes)
- [x] Typed input/output ports
- [~] DAG builder + validation (linear chain done; full DAG pending) (cycle detection, type compatibility)
- [x] Bounded `crossbeam` channels between nodes (backpressure)
- [x] Per-node worker threads (or rayon task) scheduling
- [x] EOF propagation + drain/flush semantics (decoder/encoder flushing)
- [x] Error propagation & graceful shutdown across nodes
- [x] Backpressure tuning (configurable channel depth)

### Sync
- [x] `ClockSync` engine (master clock select: audio/video/external)
- [x] Video frame decision: Present / Drop / Duplicate / Wait
- [x] Clock drift correction + threshold config

---

# PHASE 2 — Containers (`framer-format`) 🔴🟡

Native Rust demux/mux. MP4 first — most of the internet.

### Registry
- [x] `Demuxer` trait (streams, next_packet, seek)
- [x] `Muxer` trait (write_header, write_packet, finish)
- [x] Format probing / autodetection (MP4 detected via ftyp/moov) / autodetection by content + extension
- [x] Stream info model (type, codec id, time_base, duration, metadata)

### MP4 / ISO-BMFF 🔴
- [x] Box parser core (size/type cursor, 64-bit sizes, nested boxes)
- [x] `ftyp`, `moov`, `mvhd`
- [x] `trak` → `tkhd` → `mdia` → `mdhd` → `hdlr` → `minf`
- [x] Sample tables: `stsd`, `stts`, `ctts`, `stsc`, `stsz`, `stco`/`co64`, `stss`
- [x] Codec config: `avcC` (H.264), `hvcC` (H.265), `av1C`, `esds` (AAC) (H.264), `hvcC` (H.265), `av1C`, `esds` (AAC)
- [x] MP4 **demux** → packets with correct pts/dts (pts==dts until ctts)
- [~] MP4 seeking (sample tables resolved; seek API pending) (sync samples + sample-to-chunk math)
- [ ] Fragmented MP4 (`moof`/`mfra`/`sidx`) demux
- [x] MP4 **mux** (ftyp/mdat/moov, sample tables, faststart layout)
- [ ] Fragmented MP4 **mux** (for DASH/HLS-fmp4)

### Matroska / WebM 🟡
- [x] EBML parser
- [x] Segment / Tracks / Cluster / Block (SimpleBlock+BlockGroup)
- [~] MKV **demux** (no-lacing; seeking/Cues pending)
- [ ] MKV / WebM **mux**

### MPEG-TS 🟡
- [ ] TS packet (188-byte) parser, PAT/PMT
- [ ] PES depacketization, PCR/PTS extraction
- [ ] TS **demux** + TS **mux**

### Other formats 🟢
- [ ] FLV / RTMP container
- [ ] MOV (QuickTime extensions)
- [ ] OGG (Vorbis/Opus/FLAC)
- [x] WAV (RIFF/PCM) demux + mux
- [ ] MP3 (raw stream)
- [ ] AVI (legacy)
- [ ] GIF (animated, demux/mux)
- [ ] Image sequences (PNG/JPEG in/out)
- [ ] Raw / elementary streams (h264 Annex-B, aac ADTS)
- [ ] Subtitle containers (SRT, WebVTT, ASS)

---

# PHASE 3 — Codecs via FFI (`framer-codec`) 🔴

Wrap battle-tested C libs in safe traits. Ship fast, replace later.

### Codec infrastructure
- [x] `Decoder` trait (send_packet / receive_frame / flush)
- [x] `Encoder` trait (send_frame / receive_packet / flush)
- [~] Codec registry (id → factory; native rawvideo done, FFI fallback pending)
- [x] Codec parameters / options model

### Video FFI 🔴
- [ ] H.264 decode (openh264 or ffmpeg-sys)
- [ ] H.264 encode (libx264)
- [ ] H.265/HEVC decode + encode (libx265)
- [ ] AV1 decode (dav1d) + encode (libaom / rav1e)
- [ ] VP9 decode/encode (libvpx)

### Audio FFI 🔴
- [ ] AAC decode + encode (fdk-aac or ffmpeg-sys)
- [ ] Opus decode + encode (libopus)
- [ ] MP3 decode (mpg123 / minimp3) + encode (lame)
- [ ] Vorbis decode/encode

### Safety
- [ ] Safe RAII wrappers (no leaked C contexts)
- [ ] Panic-safe FFI boundary (no UB on C error returns)
- [ ] Fuzz the FFI boundary

---

# PHASE 4 — Filters & SIMD (`framer-filter`) 🔴🟡

The DSP. Where Rust SIMD earns its keep.

### Filter graph
- [x] Filter trait over `Frame`s
- [x] Filter sub-graph builder (parse `scale=...,crop=...` chains)
- [ ] Filter negotiation (format/size auto-insertion of converters)
- [ ] Multi-input / multi-output filters

### Video filters 🔴
- [ ] `format` / pixel-format convert (yuv↔rgb, etc.)
- [x] `scale` — bilinear (SIMD kernel pending)
- [ ] `scale` — bicubic / Lanczos (high quality)
- [x] `crop`
- [ ] `pad`
- [ ] `overlay` (alpha compositing)
- [ ] `transpose` / `rotate` / `flip`
- [ ] `fps` (frame rate convert: drop/dup/interp)
- [ ] `colorspace` / color matrix convert
- [ ] `eq` (brightness/contrast/gamma/saturation)
- [ ] `drawtext` / subtitle burn-in
- [x] `fade` / `blend` (SIMD alpha-blend)
- [ ] `deinterlace` (yadif-style)
- [ ] `denoise`

### Audio filters 🔴
- [~] `aformat` / sample-format passthrough
- [ ] `aresample` — sample-rate conversion (polyphase)
- [ ] `amix` — multi-stream mixing
- [ ] `volume` / gain
- [ ] `pan` / channel remap (downmix 5.1→stereo, upmix)
- [ ] `equalizer` (parametric EQ)
- [ ] `compressor` / `limiter` (dynamics)
- [ ] `atempo` (time-stretch without pitch change)

### SIMD layer 🟡
- [x] Runtime dispatch (scalar / AVX2 / AVX-512; SSE/NEON fallbacks)
- [~] SIMD kernels (alpha-blend done; convert/scale pending)
- [ ] SIMD scale kernels
- [ ] SIMD audio resample kernels
- [ ] `rayon` row/tile parallelism for filters

---

# PHASE 5 — Native Rust Codecs (`framer-codec/native`) 🔵

Remove C dependencies. Multi-year. Start simple.

### Easy wins
- [x] PCM (s16/s32/f32/u8 interleaved) decode/encode
- [x] Rawvideo decode/encode
- [ ] FLAC decode
- [ ] FLAC encode
- [ ] WavPack / ALAC (lossless)

### Medium
- [ ] Opus decode (native) 🔵
- [ ] Opus encode (native) 🔵
- [ ] AAC-LC decode (native) 🔵
- [ ] MP3 decode (native) 🔵
- [ ] Vorbis decode (native) 🔵
- [ ] JPEG decode/encode
- [ ] PNG decode/encode

### Hard (the final bosses)
- [ ] H.264 **decoder** (native): bitstream, CABAC/CAVLC, IDCT, MC, deblock 🔵
- [ ] H.264 **encoder** (native): ME, mode decision, rate control 🔵
- [ ] H.265/HEVC decode 🔵
- [ ] AV1 decode 🔵
- [ ] VP9 decode 🔵
- [ ] SIMD: IDCT / DCT kernels
- [ ] SIMD: motion compensation kernels
- [ ] SIMD: deblocking filter
- [ ] Codec conformance test vectors passing

---

# PHASE 6 — CLI & SDK (`framer-cli`, `framer-sdk`) 🔴🟡

The face of the project. Make it delightful.

### SDK (library API)
- [ ] `Transcoder` builder API
- [ ] Input/output abstraction (file, memory, stream, URL)
- [ ] High-level "remux" helper (copy streams, change container)
- [~] High-level "transcode" helper (CLI transcode done)
- [ ] Probe API (return streams/metadata, like ffprobe)
- [ ] Frame-level read/write API (decode to frames, encode from frames)
- [ ] Progress callbacks
- [ ] Cancellation / pause support

### CLI 🔴
- [~] clap arg parser (subcommands + probe flags done; ffmpeg flags pending)
- [ ] Input/output file handling, multiple inputs/outputs
- [ ] Stream mapping (`-map`)
- [x] Stream copy (`-c copy`) — remux fast path
- [ ] `-vf` / `-af` filter graph parsing
- [ ] `-ss` / `-t` / `-to` (seek, duration, trim)
- [ ] Bitrate / quality controls (`-crf`, `-b:v`, `-preset`)
- [ ] Format forcing (`-f`)
- [ ] Real progress bar (frames, fps, time, ETA, speed) via `indicatif`
- [x] Human-readable errors (no cryptic codes)
- [x] `framer probe` subcommand (ffprobe replacement, JSON output)
- [ ] `framer play` (optional, basic playback) 🟢
- [ ] Shell completions (bash/zsh/fish)
- [ ] `-y` / `-n` overwrite handling
- [ ] Metadata editing (`-metadata`)

---

# PHASE 7 — Streaming & Protocols 🟡🟢

Move beyond files.

- [ ] File/pipe I/O abstraction (already partly in SDK)
- [ ] HTTP(S) input (range requests)
- [ ] HLS demux (playlist + segments)
- [ ] HLS mux (segmenter + playlist generator)
- [ ] DASH mux
- [ ] RTMP client (publish/play)
- [ ] RTMP server 🟢
- [ ] RTP / RTSP
- [ ] SRT 🟢
- [ ] WebRTC ingest/egress 🔵
- [ ] UDP / TCP raw transport
- [ ] Live input (low-latency mode)
- [ ] Adaptive bitrate ladder generation
- [ ] Segment encryption (AES-128, SAMPLE-AES, CENC)
- [ ] Concatenation / playlist input
- [ ] Network reconnection / retry logic
- [ ] Buffering / jitter management for live
- [ ] Captured input (screen / camera / mic) 🟢

---

# PHASE 8 — Hardware Acceleration 🟡🔵

Speed at scale. All via FFI / OS APIs first.

- [ ] HW abstraction layer (device, surface, upload/download)
- [ ] NVDEC / NVENC (NVIDIA) decode/encode
- [ ] VA-API (Linux/Intel) decode/encode
- [ ] VideoToolbox (macOS/iOS) decode/encode
- [ ] Direct3D 11 / DXVA2 (Windows) decode
- [ ] Media Foundation (Windows) encode
- [ ] AMD AMF
- [ ] Vulkan Video 🔵
- [ ] Zero-copy GPU surface passthrough (no CPU roundtrip)
- [ ] HW-accelerated scale/convert (GPU filters)
- [ ] OpenCL / compute filter path 🔵
- [ ] HW fallback to software automatically

---

# PHASE 9 — Bindings & Ecosystem 🟢

Make it embeddable everywhere.

- [ ] C ABI (`framer.h`) — drop-in for C consumers
- [ ] FFmpeg-compatible CLI shim (translate `ffmpeg ...` → framer) 🟢
- [ ] Python bindings (`pyo3`)
- [ ] Node.js bindings (`napi-rs`)
- [ ] Go bindings (cgo)
- [ ] WASM target (browser transcoding)
- [ ] WASM SIMD support
- [ ] Java/JNI bindings 🟢
- [ ] .NET bindings 🟢
- [ ] crates.io publishing (each crate)
- [ ] Versioned, semver-stable public API
- [ ] API documentation (docs.rs)
- [ ] Examples gallery
- [ ] Plugin system (external codecs/filters/formats)

---

# PHASE 10 — Quality, Testing & Release 🔴

The stuff that makes it trustworthy, not just cool.

### Testing
- [~] Unit tests for every module (framer-util + framer-core covered)
- [ ] Golden-file tests (frame hash / PSNR vs FFmpeg reference)
- [ ] `cargo-fuzz` on every demuxer (malformed-input safety)
- [ ] `cargo-fuzz` on FFI boundaries
- [ ] Codec/container conformance vector suites
- [ ] A/V sync regression tests
- [ ] Round-trip tests (decode→encode→decode)
- [ ] Memory-leak detection (valgrind on FFI / miri where possible)
- [x] Cross-platform CI (Linux/macOS/Windows, x86_64 + ARM)

### Benchmarks
- [~] `criterion` micro-benchmarks (alpha-blend SIMD vs scalar)
- [ ] End-to-end transcode benchmarks vs FFmpeg
- [ ] Memory-usage benchmarks vs FFmpeg
- [ ] Published benchmark report

### Docs & Release
- [ ] Architecture / design docs (RFCs)
- [ ] Pipeline diagrams
- [ ] User guide / man pages
- [ ] Contributing guide + code of conduct
- [ ] CHANGELOG + semver policy
- [ ] Security policy + advisory process
- [ ] v0.1 release (vertical slice: MP4+H.264+AAC)
- [ ] v1.0 release criteria checklist
- [~] License compliance audit (MIT/Apache dual-license set; FFI libs TBD)
- [ ] Reproducible builds

---

## 🏁 Milestone Definitions

| Version | Definition of Done |
|--------|--------------------|
| **v0.1** | `framer -i in.mp4 -vf scale=1280:720 out.mp4` works end-to-end (FFI codecs), A/V synced, no hot-path allocs |
| **v0.2** | Stream copy / remux, probe subcommand, MKV demux, progress UI polished |
| **v0.3** | Native containers (MP4 mux + MKV + TS), full filter graph parsing |
| **v0.5** | Audio filters complete, HW accel (one backend), HLS/DASH mux |
| **v0.8** | Native simple codecs (PCM/FLAC/Opus), Python+Node bindings, WASM |
| **v1.0** | Stable API, full test/fuzz/bench suite green, docs complete, published |
| **v2.0+** | Native H.264/HEVC/AV1 decoders 🔵 (the multi-year endgame) |

---

## ⚠️ Don't-Forget Reality Checks

- [ ] **License audit first** — wrapping libx264 (GPL) / fdk-aac affects *your* license. Decide GPL vs LGPL-compatible deps **before** shipping.
- [ ] Pick the **vertical slice** and finish it before widening.
- [ ] Benchmark from day one — "10% faster, 100% safer" needs numbers.
- [ ] Every demuxer gets fuzzed — that's your headline advantage over C.
- [ ] Drain decoders/encoders on EOF (the #1 "lost last frames" bug).

---

*Tick boxes as you go. When a whole phase is green, update the Progress Snapshot
at the top. Ship the vertical slice, then widen. You've got this. 🎬⚡*
