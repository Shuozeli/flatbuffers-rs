// --ts-undefined-for-optionals: what a buffer does not have is undefined.
import assert from 'node:assert/strict';
import * as flatbuffers from 'flatbuffers';

import { Defaults } from './generated/undefined/string_defaults.js';
import { Game } from './generated/undefined/union_table.js';

const N = Game.Net;

// 1. Strings, vectors, tables and unions that are not there.
{
  // Arrange
  const buffer = () => new flatbuffers.ByteBuffer(new Uint8Array(8));

  // Act
  const texts = Defaults.Texts.getRootAsTexts(buffer());
  const wrapper = N.Wrapper.getRootAsWrapper(buffer());

  // Assert
  const missing: string | undefined = texts.missing();
  assert.equal(missing, undefined);
  assert.equal(texts.missingNumbersArray(), undefined);
  assert.equal(texts.quotes(), 'a"b\\c\'d');
  assert.equal(wrapper.unpack().msg, undefined);
}

// 2. An object without values goes through a buffer unchanged.
{
  // Arrange
  const command = new N.CommandT();
  const builder = new flatbuffers.Builder(64);

  // Act
  builder.finish(new N.WrapperT(N.AnyMsg.Command, command).pack(builder));
  const bytes = new flatbuffers.ByteBuffer(builder.asUint8Array());
  const unpacked = N.Wrapper.getRootAsWrapper(bytes).unpack();

  // Assert
  assert.deepEqual(unpacked.msg, command);
}
