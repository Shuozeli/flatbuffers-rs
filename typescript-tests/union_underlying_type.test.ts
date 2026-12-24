import assert from 'node:assert/strict';
import * as flatbuffers from 'flatbuffers';

import {
  NumberT,
  Signed16,
  Signed8,
  TextT,
  Unsigned16,
  Unsigned32,
  Wide,
  WideList,
  WideListT,
  WideT,
} from './generated/modules/union_underlying_type.js';

const original = new WideT(
  Signed8.Text, new TextT('a'),
  Signed16.Number, new NumberT(1),
  Unsigned16.Text, new TextT('c'),
  Unsigned32.Text, new TextT('d'),
);

const builder = new flatbuffers.Builder();
builder.finish(original.pack(builder));
const buffer = new flatbuffers.ByteBuffer(builder.asUint8Array());
const wide = Wide.getRootAsWide(buffer);

assert.equal(wide.aType(), 127);
assert.equal(wide.bType(), -5);
assert.equal(wide.cType(), 65535);
assert.equal(wide.dType(), 4000000000);
assert.deepEqual(wide.unpack(), original);

const list = new WideListT(
  [Signed16.Number, Signed16.NONE, Signed16.Text],
  [new NumberT(3), null, new TextT('f')],
  [Signed8.Text],
  [new TextT('g')],
);
const listBuilder = new flatbuffers.Builder();
listBuilder.finish(list.pack(listBuilder));
const listBuffer = new flatbuffers.ByteBuffer(listBuilder.asUint8Array());
const wideList = WideList.getRootAsWideList(listBuffer);

assert.equal(wideList.itemsType(0), -5);
assert.equal(wideList.itemsType(2), 666);
assert.deepEqual(wideList.unpack(), list);

console.log('union_underlying_type: ok');
