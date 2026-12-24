// Conversions between C++ types and those of the C interface.

#ifndef FLATC_RS_CONVERT_H_
#define FLATC_RS_CONVERT_H_

#include <cstring>
#include <string>
#include <vector>

#include "flatc_rs.h"

namespace flatc_rs {

inline FlatcRsBytes Bytes(const void* data, size_t size) {
  return FlatcRsBytes{static_cast<const uint8_t*>(data), size};
}
inline FlatcRsBytes Bytes(const std::string& text) {
  return Bytes(text.data(), text.size());
}
inline FlatcRsBytes Bytes(const char* text) {
  return Bytes(text, strlen(text));
}
inline FlatcRsBytes Bytes(const std::vector<uint8_t>& buffer) {
  return Bytes(buffer.data(), buffer.size());
}

inline std::string ToString(FlatcRsBytes bytes) {
  return std::string(reinterpret_cast<const char*>(bytes.data), bytes.size);
}

// A sink that replaces the content of a `std::string` or vector of bytes.
template <typename T>
FlatcRsSink SinkTo(T* target) {
  return FlatcRsSink{target, [](void* context, FlatcRsBytes bytes) {
                       static_cast<T*>(context)->assign(
                           bytes.data, bytes.data + bytes.size);
                     }};
}

}  // namespace flatc_rs

#endif  // FLATC_RS_CONVERT_H_
