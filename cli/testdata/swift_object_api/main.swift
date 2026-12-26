import FlatBuffers
import Foundation

// Test driver for generated Swift; see swift_object_api_test.rs.

let arguments = CommandLine.arguments
let input = try Data(contentsOf: URL(fileURLWithPath: arguments[2]))
var buffer = ByteBuffer(data: input)
let root: Scene_Root = try getCheckedRoot(byteBuffer: &buffer, fileId: Scene_Root.id)
let output: Data
switch arguments[1] {
case "repack":
  var object: Scene_RootT? = root.unpack()
  var builder = FlatBufferBuilder(initialSize: 1)
  let offset = Scene_Root.pack(&builder, obj: &object)
  Scene_Root.finish(&builder, end: offset)
  output = builder.data
case "json":
  let encoder = JSONEncoder()
  encoder.outputFormatting = .sortedKeys
  output = try encoder.encode(root)
default: fatalError("unknown command \(arguments[1])")
}
try output.write(to: URL(fileURLWithPath: arguments[3]))
