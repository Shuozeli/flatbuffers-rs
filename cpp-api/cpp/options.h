#ifndef FLATC_RS_OPTIONS_H_
#define FLATC_RS_OPTIONS_H_

#include <string>

#include "flatbuffers/idl.h"
#include "flatc_rs.h"

namespace flatc_rs {

// Valid as long as `options` is.
FlatcRsOptions Options(const flatbuffers::IDLOptions& options);

// Save a text file as `options` says.
bool Save(const flatbuffers::IDLOptions& options, const std::string& path,
          const std::string& text);

}  // namespace flatc_rs

#endif  // FLATC_RS_OPTIONS_H_
