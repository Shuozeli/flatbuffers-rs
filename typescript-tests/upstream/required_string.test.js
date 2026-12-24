// Copied from upstream `tests/ts/JavaScriptRequiredStringTest.js`, FlatBuffers v26.12.11,
// with only the paths changed.
// Copyright 2014 Google Inc., Apache License 2.0.
import assert from 'assert'
import * as flatbuffers from 'flatbuffers';

import {Foo} from '../dist/generated/upstream/required_strings/required-strings/foo.js';


var builder = new flatbuffers.Builder();

function main() {
  testMissingFirstRequiredString();
  builder.clear();
  testMissingSecondRequiredString();
}

function testMissingFirstRequiredString() {
  const undefined_string = builder.createString(undefined);
  const defined_string = builder.createString('cat');

  assert.throws(() => Foo.createFoo(builder, undefined_string, defined_string));
}

function testMissingSecondRequiredString() {
  const defined_string = builder.createString('cat');
  const undefined_string = builder.createString(undefined);

  assert.throws(() => Foo.createFoo(builder, defined_string, undefined_string));
}

main();
