<!-- agent-updated: 2026-12-23T14:48:22Z -->
# Upstream Test Data

Copies from the `tests/` directory (and `reflection/reflection.fbs`) of
[google/flatbuffers](https://github.com/google/flatbuffers), release v26.12.11,
under the Apache License 2.0. Paths are the same as upstream, except for
`java/` (`java/src/test/java/`), `kotlin/` (`tests/KotlinTest.kt` and `commonTest` of
`kotlin/flatbuffers-kotlin`) and
`swift/Tests/` (`tests/swift/Tests/`).

Do not edit the schemas and the data: they show that this compiler agrees with
the official one. Test sources that were changed say so at their top.

[docs/upstream-tests.md](../../docs/upstream-tests.md) lists which tests use
them, and what is not covered.
