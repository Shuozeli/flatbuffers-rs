// Defaults of strings and vectors: they keep their value, whatever characters
// they have, and are never null.
import assert from 'node:assert/strict';
import * as flatbuffers from 'flatbuffers';

import { Defaults } from './generated/modules/string_defaults.js';

// The bytes of each default, so that they need no escapes here.
const expected = {
  quotes: [97, 34, 98, 92, 99, 39, 100],
  lines: [97, 10, 98, 13, 9, 99],
  controls: [0, 49, 127, 194, 133],
  separators: [226, 128, 168, 226, 128, 174],
  unicode: [195, 169, 228, 187, 153, 240, 159, 152, 128],
  code: [39, 59, 32, 116, 104, 114, 111, 119, 32, 49, 59, 32, 39],
  zero: [48],
  empty: [],
};
const names = Object.keys(expected) as (keyof typeof expected)[];

function emptyTexts(): Defaults.Texts {
  return Defaults.Texts.getRootAsTexts(new flatbuffers.ByteBuffer(new Uint8Array(8)));
}

// 1. The accessors of a buffer without the fields.
{
  // Arrange
  const texts = emptyTexts();

  // Act
  const actual = names.map((name) => [...Buffer.from(texts[name]() as string)]);

  // Assert
  assert.deepEqual(actual, Object.values(expected));
  assert.equal(texts.missing(), null);
}

// 2. The object API.
{
  // Act
  const texts = new Defaults.TextsT();

  // Assert
  const actual = names.map((name) => [...Buffer.from(texts[name] as string)]);
  assert.deepEqual(actual, Object.values(expected));
  assert.equal(texts.missing, null);
}

// 3. A string with a default can be read as bytes too.
{
  // Arrange
  const builder = new flatbuffers.Builder(64);
  builder.finish(new Defaults.TextsT().pack(builder));
  const buffer = new flatbuffers.ByteBuffer(builder.asUint8Array());

  // Act
  const bytes = Defaults.Texts.getRootAsTexts(buffer).unicode(flatbuffers.Encoding.UTF8_BYTES);

  // Assert
  assert.deepEqual([...bytes as Uint8Array], expected.unicode);
}

// 4. The array of a vector with a default is never null.
{
  // Arrange
  const texts = emptyTexts();

  // Act
  const numbers: Int32Array = texts.numbersArray();

  // Assert
  assert.equal(numbers.length, 0);
  assert.equal(texts.missingNumbersArray(), null);
}
