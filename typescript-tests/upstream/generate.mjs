// Generates the TypeScript code of the upstream schemas into
// `generated/upstream/`, with the options that upstream's
// `tests/ts/TypeScriptTest.py` gives to flatc.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const data = '../testdata/upstream';

const undefinedForOptionals = ['--ts-undefined-for-optionals'];

// Output directory, schemas, include directory and more options.
const outputs = [
  [
    'monster_test',
    ['monster_test.fbs', 'include_test/include_test1.fbs', 'include_test/sub/include_test2.fbs'],
    `${data}/include_test`,
  ],
  ['union_vector', ['union_vector/union_vector.fbs']],
  ['union_underlying_type', ['union_underlying_type_test.fbs']],
  ['arrays_test_complex', ['ts/arrays_test_complex/arrays_test_complex.fbs']],
  ['required_strings', ['required_strings.fbs']],
  ['optional_scalars', ['optional_scalars.fbs']],
  ['non_zero_enum', ['non_zero_enum.fbs']],
  ['long_namespace', ['long_namespace.fbs']],
  ['longer_namespace', ['longer_namespace.fbs']],
  [
    'typescript_keywords',
    [
      'ts/typescript_keywords.fbs',
      'ts/test_dir/typescript_include.fbs',
      'ts/test_dir/typescript_transitive_include.fbs',
      'reflection/reflection.fbs',
    ],
    data,
  ],
  ['relative_imports', ['ts/relative_imports/relative_imports.fbs']],
  ['even_more_defaults', ['even_more_defaults.fbs']],
  ['cross_namespace_pack', ['cross_namespace_pack_test.fbs']],
  ['union_name', ['union_name_test.fbs']],
  ['union_vector_field_case', ['union_vector_field_case_test.fbs']],
  [
    'undefined_for_optionals',
    [
      'optional_scalars.fbs',
      'even_more_defaults.fbs',
      'monster_test.fbs',
      'include_test/include_test1.fbs',
      'include_test/sub/include_test2.fbs',
      'union_vector/union_vector.fbs',
      'union_vector_field_case_test.fbs',
      'ts/arrays_test_complex/arrays_test_complex.fbs',
    ],
    `${data}/include_test`,
    undefinedForOptionals,
  ],
];

for (const [name, schemas, include, options = []] of outputs) {
  const args = [
    'run', '--release', '--quiet', '--locked',
    '-p', 'flatc-rs-compiler', '--features', 'cli', '--bin', 'flatc', '--',
    '--ts', '--gen-name-strings', '--gen-mutable', '--gen-object-api', ...options,
    ...(include ? ['-I', include] : []),
    '-o', `generated/upstream/${name}`,
    ...schemas.map((schema) => `${data}/${schema}`),
  ];
  const { status, error } = spawnSync('cargo', args, { cwd: root, stdio: 'inherit' });
  if (error) throw error;
  if (status !== 0) process.exit(status ?? 1);
}
