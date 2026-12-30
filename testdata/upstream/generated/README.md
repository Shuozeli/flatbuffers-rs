<!-- agent-updated: 2026-12-30T09:12:44Z -->
# Output of the official compiler

Each directory `<language>/<case>/` holds what the official `flatc` 26.12.11
writes for a schema of `testdata/upstream`:

- `args`: the command-line arguments, one per line. Schema and include paths
  are relative to `testdata/upstream`; the test selects the output directory.
- `expected/`: the generated files.

`schemas/` has schemas that we wrote for these cases. The cases in
`../generated-grpc/` compare only the gRPC files and belong to
`cli/tests/grpc_codegen_test.rs`.

`schema_verdicts.txt` has 3,000 small schemas, right and wrong ones, each with
whether the official `flatc -b --schema` accepts it. They belong to
`upstream-tests/tests/schema_verdict_test.rs`.

`cli/tests/official_output_test.rs` requires that our output is the same,
byte for byte. To add a case, write its `args` file and let the official
compiler fill in the rest; never edit `expected/` by hand:

```bash
OFFICIAL_FLATC=/path/to/flatc UPDATE_GOLDEN=1 cargo test --release -p flatc-rs --test official_output_test
```

With `OFFICIAL_FLATC` set, `-- --ignored` compares every language on every
schema of `testdata/upstream`.
