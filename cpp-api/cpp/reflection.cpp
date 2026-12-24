#include "flatbuffers/reflection.h"

#include "convert.h"

using flatc_rs::Bytes;
using flatc_rs::SinkTo;

namespace flatbuffers {

namespace {

int8_t Number(reflection::BaseType type) { return static_cast<int8_t>(type); }

template <typename T>
const uint8_t* Address(const T* object) {
  return reinterpret_cast<const uint8_t*>(object);
}

}  // namespace

int64_t GetAnyValueI(reflection::BaseType type, const uint8_t* data) {
  return flatc_rs_get_integer(Number(type), data);
}

double GetAnyValueF(reflection::BaseType type, const uint8_t* data) {
  return flatc_rs_get_float(Number(type), data);
}

std::string GetAnyValueS(reflection::BaseType type, const uint8_t* data,
                         const reflection::Schema* schema, int type_index) {
  std::string text;
  flatc_rs_get_text(Number(type), data, Address(schema), type_index,
                    SinkTo(&text));
  return text;
}

void SetAnyValueI(reflection::BaseType type, uint8_t* data, int64_t val) {
  flatc_rs_set_integer(Number(type), data, val);
}

void SetAnyValueF(reflection::BaseType type, uint8_t* data, double val) {
  flatc_rs_set_float(Number(type), data, val);
}

void SetAnyValueS(reflection::BaseType type, uint8_t* data, const char* val) {
  flatc_rs_set_text(Number(type), data, Bytes(val));
}

void ForAllFields(const reflection::Object* object, bool reverse,
                  std::function<void(const reflection::Field*)> func) {
  flatc_rs_visit_fields(
      Address(object), reverse, &func, [](void* context, const uint8_t* field) {
        (*static_cast<std::function<void(const reflection::Field*)>*>(context))(
            reinterpret_cast<const reflection::Field*>(field));
      });
}

void SetString(const reflection::Schema& schema, const std::string& val,
               const String* str, std::vector<uint8_t>* flatbuf,
               const reflection::Object* root_table) {
  std::vector<uint8_t> result;
  const auto position = static_cast<size_t>(Address(str) - flatbuf->data());
  flatc_rs_set_string(Address(&schema), Address(root_table), Bytes(*flatbuf),
                      position, Bytes(val), SinkTo(&result));
  *flatbuf = std::move(result);
}

uint8_t* ResizeAnyVector(const reflection::Schema& schema, uoffset_t newsize,
                         const VectorOfAny* vec, uoffset_t num_elems,
                         uoffset_t elem_size, std::vector<uint8_t>* flatbuf,
                         const reflection::Object* root_table) {
  std::vector<uint8_t> result;
  const FlatcRsVector vector = {
      static_cast<size_t>(Address(vec) - flatbuf->data()), num_elems,
      elem_size};
  const auto start = flatc_rs_resize_vector(
      Address(&schema), Address(root_table), Bytes(*flatbuf), vector, newsize,
      SinkTo(&result));
  *flatbuf = std::move(result);
  return flatbuf->data() + start;
}

const uint8_t* AddFlatBuffer(std::vector<uint8_t>& flatbuf,
                             const uint8_t* newbuf, size_t newlen) {
  std::vector<uint8_t> result;
  const auto root =
      flatc_rs_add_buffer(Bytes(flatbuf), Bytes(newbuf, newlen), SinkTo(&result));
  if (!root) return nullptr;
  flatbuf = std::move(result);
  return flatbuf.data() + root;
}

namespace {

struct Target {
  FlatBufferBuilder& builder;
  bool use_string_pooling;
};

FlatBufferBuilder& BuilderOf(void* context) {
  return static_cast<Target*>(context)->builder;
}

FlatcRsBuilder Functions(Target* target) {
  FlatcRsBuilder functions;
  functions.context = target;
  functions.string = [](void* context, FlatcRsBytes text) -> uint32_t {
    const auto data = reinterpret_cast<const char*>(text.data);
    return static_cast<Target*>(context)->use_string_pooling
               ? BuilderOf(context).CreateSharedString(data, text.size).o
               : BuilderOf(context).CreateString(data, text.size).o;
  };
  functions.offsets = [](void* context, const uint32_t* offsets,
                         size_t count) -> uint32_t {
    const std::vector<Offset<void>> elements(offsets, offsets + count);
    return BuilderOf(context).CreateVector(elements).o;
  };
  functions.vector = [](void* context, const uint8_t* data, size_t count,
                        size_t size, size_t alignment) -> uint32_t {
    auto& builder = BuilderOf(context);
    builder.StartVector(count, size, alignment);
    builder.PushBytes(data, size * count);
    return builder.EndVector(count);
  };
  functions.structure = [](void* context, const uint8_t* data, size_t size,
                           size_t alignment) -> uint32_t {
    auto& builder = BuilderOf(context);
    builder.StartStruct(alignment);
    builder.PushBytes(data, size);
    return builder.EndStruct();
  };
  functions.start_table = [](void* context) -> uint32_t {
    return BuilderOf(context).StartTable();
  };
  functions.inline_field = [](void* context, uint16_t field,
                              const uint8_t* data, size_t size,
                              size_t alignment) {
    auto& builder = BuilderOf(context);
    builder.Align(alignment);
    builder.PushBytes(data, size);
    builder.TrackField(field, builder.GetSize());
  };
  functions.offset_field = [](void* context, uint16_t field, uint32_t offset) {
    BuilderOf(context).AddOffset(field, Offset<void>(offset));
  };
  functions.end_table = [](void* context, uint32_t start) -> uint32_t {
    return BuilderOf(context).EndTable(start);
  };
  return functions;
}

}  // namespace

Offset<const Table*> CopyTable(FlatBufferBuilder& fbb,
                               const reflection::Schema& schema,
                               const reflection::Object& objectdef,
                               const Table& table, bool use_string_pooling) {
  Target target = {fbb, use_string_pooling};
  return flatc_rs_copy_table(Functions(&target), Address(&schema),
                             Address(&objectdef), Address(&table));
}

bool Verify(const reflection::Schema& schema, const reflection::Object& root,
            const uint8_t* buf, size_t length, uoffset_t max_depth,
            uoffset_t max_tables) {
  return flatc_rs_verify(Address(&schema), Address(&root), Bytes(buf, length),
                         0, max_depth, max_tables);
}

bool VerifySizePrefixed(const reflection::Schema& schema,
                        const reflection::Object& root, const uint8_t* buf,
                        size_t length, uoffset_t max_depth,
                        uoffset_t max_tables) {
  return flatc_rs_verify(Address(&schema), Address(&root), Bytes(buf, length),
                         sizeof(uoffset_t), max_depth, max_tables);
}

}  // namespace flatbuffers
