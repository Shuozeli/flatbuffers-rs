// Strict-mode compile + runtime checks for bit_flags enums and for integer
// defaults at the ends of the 64-bit ranges.
import assert from 'node:assert/strict';
import * as flatbuffers from 'flatbuffers';

import { Flags } from './generated/modules/bit_flags.js';

const { Access, File, FileT, PairT } = Flags;

function fileOf(bytes: Uint8Array): InstanceType<typeof File> {
  return File.getRootAsFile(new flatbuffers.ByteBuffer(bytes));
}

// 1. Members have the value of their bit.
{
  // Arrange
  const expected = [1, 2, 128];

  // Act
  const actual = [Access.Read, Access.Write, Access.Admin];

  // Assert
  assert.deepEqual(actual, expected);
}

// 2. Absent fields read as their declared defaults.
{
  // Arrange
  const builder = new flatbuffers.Builder(64);
  File.startFile(builder);
  builder.finish(File.endFile(builder));

  // Act
  const file = fileOf(builder.asUint8Array());

  // Assert
  assert.equal(file.access(), 0);
  assert.equal(file.fallback(), 128);
  assert.equal(file.combined(), 3);
  assert.equal(file.low(), -(2n ** 63n));
  assert.equal(file.high(), 2n ** 64n - 1n);
}

// 3. Flags survive an object-API round trip.
{
  // Arrange
  const input = new FileT(
    Access.Read | Access.Admin,
    Access.Write,
    Access.Read,
    [Access.Admin, Access.Write],
    new PairT(Access.Admin, Access.Read),
    0n,
    0n,
  );
  const builder = new flatbuffers.Builder(64);

  // Act
  builder.finish(input.pack(builder));
  const output = fileOf(builder.asUint8Array()).unpack();

  // Assert
  assert.deepEqual(output, input);
}

console.log('bit_flags: ok');
