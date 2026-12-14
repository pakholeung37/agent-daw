# Working in Agent DAW

Read MONOREPO.md for ownership. Run commands at the repository root. Use the pinned Rust toolchain and uv with Python 3.14.

```sh
uv sync --locked
uv run --locked python tools/dev.py check
uv run --locked python tools/dev.py test --domain sdk
uv run --locked python tools/dev.py test --domain viewer
uv run --locked python tools/dev.py test
```

Set DAW_SF2 to an external SoundFont to include the optional instrument test. The SDK gate builds daw-runtime before running Python integration tests. For a focused Rust change use cargo test --locked -p PACKAGE. Plain cargo test only covers default members. UI smoke tests require a native desktop.

Update tools/workspace/package-domains.json when changing Cargo membership. The check command verifies membership, dependency direction, formatting and Clippy. Generated files, audio banks and disposable projects go under target/. Keep the repository independent of sibling checkouts.

Prefer existing libraries and standard formats. Preserve headless operation, a read-only viewer and a single SDK publication path. Keep creative policy out of the platform. Agent code may store arbitrary JSON under metadata. Test format changes with native round trips and supported MIDI cases. Keep SDK errors observable and avoid implicit retries of a mutation.

## Optional native plugins

Run `uv run --locked python tools/dev.py plugins` to build the JUCE and sfizz headless worker (CMake, Ninja, C++20). Rebuild after native changes. Use `plugins --fixture` then `test --fixture` to exercise JUCE's example VST3 instrument and effect and, on macOS, installed Apple AUs. Test plugins stay in target/native. Set DAW_SF2 to include the SF2 gate. Run `demo --au` or `review --au` on macOS. Keep the protocol between daw-host and native/plugin-host private. No plugin code should run in the runtime or viewer processes.

Use `demo --sfz /path/to/map.sfz` to audition an external library. SFZ integration tests use disposable samples and run when the worker is built. Keep SFZ parsing and sample decoding in sfizz.

Set DAW_EXS to an installed, playable EXS piano on macOS to enable native round-trip tests. Use `demo --exs "Yamaha Grand Piano"` or a specific file to audition. Keep catalog discovery separate from playback verification. Do not commit local library catalogs, samples or generated projects.
