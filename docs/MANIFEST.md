<!-- agent-updated: 2026-12-26T00:39:34Z -->
# Documentation Manifest

| Document | Purpose | Update triggers |
|---|---|---|
| [Cargo build integration](cargo-build-integration.md) | `flatc_rs_compiler::build` setup, options, incremental contract, errors, and tests | Build helper API, compiler dependency reporting, Cargo freshness behavior |
| [C++ library](cpp-api.md) | `cpp-api/`: the official C++ library API on top of this compiler, its limits and tests | `cpp-api/`, upstream version |
| [Flag parity](flag-parity.md) | Flags of upstream `flatc`, and what is different here | CLI flags, language backends, parity behavior |
| [Languages](languages.md) | What each language supports, how it was tested, differences from upstream | Any code generator, its tests, FlatBuffers runtime version |
| [Releasing](releasing.md) | Package and release process | Public crate set, package commands, release gates |
| [Swift, Java and Kotlin](swift-java-kotlin.md) | Support, limits, upstream differences and tests of the three backends | Swift, Java or Kotlin generators, their tests, FlatBuffers runtime version |
| [Upstream tests](upstream-tests.md) | Which tests of google/flatbuffers run here, which do not and why, deliberate differences | `testdata/upstream/`, `upstream-tests/`, upstream version |
| [Rust pluggable buffer design](rust-pluggable-buffer-design.md) | Pluggable reader architecture and invariants | Runtime traits, generated reader/builder behavior |
| [2026-03-26 quality audit](archive/2026-03-26_code-quality-audit.md) | Historical completed audit | Archive only |
| [2026-04-04 quality findings](archive/2026-04-04_code-quality-findings.md) | Historical review findings | Archive only |
