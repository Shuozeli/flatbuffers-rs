"""Writes and reads the tables of object_api.fbs with the generated code.

The argument is the layout of the code: `modules` or `onefile`.
"""

import importlib
import sys
import unittest

import flatbuffers

LAYOUT = sys.argv.pop()
FILES = {"app": "object_api_generated", "shared.types": "object_api_types_generated"}


def load(namespace, module, name=None):
  """Returns a class or function of the module of a type."""
  path = FILES[namespace] if LAYOUT == "onefile" else namespace + "." + module
  return getattr(importlib.import_module(path), name or module)


def finish(root):
  builder = flatbuffers.Builder(0)
  builder.Finish(root.Pack(builder))
  return builder.Output()


def new(namespace, table, **members):
  return load(namespace, table, table + "T")(**members)


def round_trip(**members):
  buffer = finish(new("app", "Root", **members))
  return load("app", "Root", "RootT").InitFromPackedBuf(buffer)


class ObjectApiTest(unittest.TestCase):

  def test_vectors_keep_all_elements(self):
    root = round_trip(numbers=[1, -2, 3], flags=[True, False], names=["a", "b"])
    self.assertEqual(root.numbers, [1, -2, 3])
    self.assertEqual(root.flags, [True, False])
    self.assertEqual(root.names, [b"a", b"b"])

  def test_types_of_other_files_are_found(self):
    root = round_trip(
        points=[new("shared.types", "Point", x=1, y=2)],
        payload=new("shared.types", "Payload", text="t", numbers=[4, 5]),
    )
    self.assertEqual([(p.x, p.y) for p in root.points], [(1, 2)])
    self.assertEqual(root.payload.numbers, [4, 5])

  def test_union_members_are_unpacked(self):
    kinds = load("app", "note_or_payload")
    note = round_trip(
        contentType=kinds.Note, content=new("app", "Note", text="n")
    )
    payload = round_trip(
        contentType=kinds.shared_types_Payload,
        content=new("shared.types", "Payload", numbers=[6]),
    )
    self.assertEqual(note.content.text, b"n")
    self.assertEqual(payload.content.numbers, [6])

  def test_nested_buffers_are_read_with_their_type(self):
    note = finish(new("app", "Note", text="inner"))
    payload = finish(new("shared.types", "Payload", numbers=[7, 8]))
    buffer = finish(
        new("app", "Root", noteBytes=list(note), payloadBytes=list(payload))
    )
    root = load("app", "Root").GetRootAs(buffer)
    self.assertEqual(root.NoteBytesNestedRoot().Text(), b"inner")
    self.assertEqual(root.PayloadBytesNestedRoot().Numbers(1), 8)

  def test_vector_helpers_take_any_iterable(self):
    builder = flatbuffers.Builder(0)
    texts = (builder.CreateString(text) for text in ["x", "y"])
    names = load("app", "Root", "RootCreateNamesVector")(builder, texts)
    numbers = load("app", "Root", "RootCreateNumbersVector")(builder, range(3))
    points = load("app", "Root", "RootCreatePointsVector")(
        builder, [new("shared.types", "Point", x=i, y=-i) for i in range(2)]
    )
    load("app", "Root", "RootStart")(builder)
    load("app", "Root", "RootAddNames")(builder, names)
    load("app", "Root", "RootAddNumbers")(builder, numbers)
    load("app", "Root", "RootAddPoints")(builder, points)
    builder.Finish(load("app", "Root", "RootEnd")(builder))
    root = load("app", "Root", "RootT").InitFromPackedBuf(builder.Output())
    self.assertEqual(root.names, [b"x", b"y"])
    self.assertEqual(root.numbers, [0, 1, 2])
    self.assertEqual([(p.x, p.y) for p in root.points], [(0, 0), (1, -1)])


if __name__ == "__main__":
  unittest.main()
