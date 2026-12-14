# Workspace

All Rust packages live directly under `crates/` in one Cargo workspace. The pure Python client is an editable uv package in the same tree. Cargo.lock and uv.lock belong to the root. The native viewer depends on SDK-side crates. SDK-side crates stay independent of GPUI and the audio output device.

| Area | Package | Ownership |
| --- | --- | --- |
| Contract | daw-contract | Versioned data shapes and request schema |
| Model | daw-core | Technical constraints, tempo integration and ordered events |
| Storage | daw-project | Atomic native saves, MIDI file adapters using midly |
| Instruments | daw-host | Instrument catalog, SF2 presets through RustySynth, SFZ through sfizz, EXS through macOS AUSampler and native plugin isolation |
| Audio | daw-engine | Block scheduling, WAV clips through hound, offline instrument and insert routing, range renders, grouped stems and meters |
| Publication | daw-sdk | Snapshot ownership, revision checks and history |
| Services | daw-runtime | Stdio and Unix connections, request dispatch |
| Services | daw-observe | Read-only project diagnostics, event counts, ranges and frame lengths |
| Clients | daw-python | Python transport, editable draft data, tempo and MIDI helpers, optional local audio measurement |
| Clients | daw-viewer-core | Platform-independent timeline projection |
| Clients | daw-viewer | GPUI Kit desktop review and rodio playback |

A Python draft holds detached data and its base revision. Commit validates a complete replacement before swapping the immutable Rust snapshot. Edits, loads, undo and redo pass through Session. Rendering captures a snapshot or uses the supplied draft, then releases the session lock. Each connection has synchronous request/response ordering. The viewer opens a saved project through daw-project and never mutates the session.

Keep experiments and examples above this boundary. Clients can use any composition libraries, names, tags, harmonic systems and workflows. Core validates representability, identity and timing. Musical choices remain unconstrained by the platform.

The optional C++20 target in `native/plugin-host/` uses JUCE's headless module. It handles SFZ via the statically linked sfizz library, VST3 and synchronous macOS Audio Units. Each active SFZ track gets one offline instance with its own tempo and MIDI event stream. The project stores the external map path and bypass flag. The worker exchanges JSON and interleaved float PCM in a private per-job directory. A fresh process is used per bundle probe and per rendered plugin or SFZ track. No native plugin headers or dependencies enter Cargo. The ordinary SF2 and PCM paths work without a worker. The plugins build uses pinned upstream source with a checksum, outside the source tree.

Instrument discovery is implemented in daw-host on the runtime machine. EXS and SFZ maps are listed by path. SF2 presets include bank and program. Effects are excluded from the instrument catalog. Bind a catalog entry with the Python SDK and persist the resulting instrument slot in the project. EXS is loaded directly into the JUCE-hosted Apple sampler in the worker. SF2 is rendered in daw-engine through daw-host before native inserts and shared banks are cached for one bounce. Audition uses an unpublished project through the normal render operation.
