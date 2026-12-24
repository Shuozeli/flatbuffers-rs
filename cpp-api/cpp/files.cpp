#include <clocale>
#include <cstdio>

#include "convert.h"
#include "flatbuffers/file_manager.h"
#include "flatbuffers/util.h"
#include "options.h"

using flatc_rs::Bytes;
using flatc_rs::SinkTo;

namespace flatbuffers {

namespace {

bool LoadFileRaw(const char* name, bool binary, std::string* buf) {
  (void)binary;
  return flatc_rs_load_file(Bytes(name), SinkTo(buf));
}

bool FileExistsRaw(const char* name) {
  return flatc_rs_file_exists(Bytes(name));
}

LoadFileFunction load_file_function = LoadFileRaw;
FileExistsFunction file_exists_function = FileExistsRaw;

std::string ToPath(FlatcRsPathOperation operation, const std::string& first,
                   const std::string& second = std::string()) {
  std::string result;
  flatc_rs_path(operation, Bytes(first), Bytes(second), SinkTo(&result));
  return result;
}

}  // namespace

bool LoadFile(const char* name, bool binary, std::string* buf) {
  return load_file_function(name, binary, buf);
}

bool FileExists(const char* name) { return file_exists_function(name); }

bool DirExists(const char* name) { return flatc_rs_is_directory(Bytes(name)); }

LoadFileFunction SetLoadFileFunction(LoadFileFunction function) {
  const auto previous = load_file_function;
  load_file_function = function ? function : LoadFileRaw;
  return previous;
}

FileExistsFunction SetFileExistsFunction(FileExistsFunction function) {
  const auto previous = file_exists_function;
  file_exists_function = function ? function : FileExistsRaw;
  return previous;
}

bool SaveFile(const char* name, const char* buf, size_t len, bool binary) {
  (void)binary;
  return flatc_rs_save_file(Bytes(name), Bytes(buf, len));
}

std::string StripExtension(const std::string& filepath) {
  return ToPath(kFlatcRsStripExtension, filepath);
}

std::string GetExtension(const std::string& filepath) {
  return ToPath(kFlatcRsExtension, filepath);
}

std::string StripPath(const std::string& filepath) {
  return ToPath(kFlatcRsFileName, filepath);
}

std::string StripFileName(const std::string& filepath) {
  return ToPath(kFlatcRsDirectory, filepath);
}

std::string StripPrefix(const std::string& filepath,
                        const std::string& prefix_to_remove) {
  return ToPath(kFlatcRsStripPrefix, filepath, prefix_to_remove);
}

std::string ConCatPathFileName(const std::string& path,
                               const std::string& filename) {
  return ToPath(kFlatcRsJoin, path, filename);
}

std::string PosixPath(const char* path) { return ToPath(kFlatcRsPosix, path); }

std::string PosixPath(const std::string& path) {
  return ToPath(kFlatcRsPosix, path);
}

void EnsureDirExists(const std::string& filepath) {
  flatc_rs_create_directories(Bytes(filepath));
}

std::string FilePath(const std::string& project, const std::string& filePath,
                     bool absolute) {
  return absolute ? AbsolutePath(filePath)
                  : RelativeToRootPath(project, filePath);
}

std::string AbsolutePath(const std::string& filepath) {
  return ToPath(kFlatcRsAbsolute, filepath);
}

std::string RelativeToRootPath(const std::string& project,
                               const std::string& filepath) {
  return ToPath(kFlatcRsRelativeToRoot, project, filepath);
}

std::string RemoveStringQuotes(const std::string& s) {
  return ToPath(kFlatcRsStripQuotes, s);
}

std::string ConvertCase(const std::string& input, Case output_case,
                        Case input_case) {
  std::string result;
  flatc_rs_convert_case(Bytes(input), static_cast<int32_t>(output_case),
                        static_cast<int32_t>(input_case), SinkTo(&result));
  return result;
}

bool ReadEnvironmentVariable(const char* var_name, std::string* _value) {
  std::string value;
  if (!flatc_rs_environment_variable(Bytes(var_name), SinkTo(&value))) {
    return false;
  }
  if (_value) *_value = value;
  return true;
}

// The locale of the C library is only there for the C++ headers. Nothing in the
// Rust library depends on it.

bool SetGlobalTestLocale(const char* locale_name, std::string* _value) {
  const auto locale = setlocale(LC_ALL, locale_name);
  if (!locale) return false;
  if (_value) *_value = locale;
  return true;
}

#if defined(FLATBUFFERS_LOCALE_INDEPENDENT) && \
    (FLATBUFFERS_LOCALE_INDEPENDENT > 0)

ClassicLocale ClassicLocale::instance_;

ClassicLocale::ClassicLocale() : locale_(newlocale(LC_ALL_MASK, "C", nullptr)) {}
ClassicLocale::~ClassicLocale() { freelocale(locale_); }

#endif

bool RealFileSaver::SaveFile(const char* name, const char* buf, size_t len,
                             bool binary) {
  return flatbuffers::SaveFile(name, buf, len, binary);
}

bool FileNameSaver::SaveFile(const char* name, const char* buf, size_t len,
                             bool binary) {
  (void)buf;
  (void)len;
  (void)binary;
  file_names_.insert(name);
  return true;
}

void FileNameSaver::Finish() {
  for (const auto& name : file_names_) printf("%s\n", name.c_str());
}

}  // namespace flatbuffers

namespace flatc_rs {

bool Save(const flatbuffers::IDLOptions& options, const std::string& path,
          const std::string& text) {
  if (options.file_saver) {
    return options.file_saver->SaveFile(path.c_str(), text, false);
  }
  return flatbuffers::SaveFile(path.c_str(), text, false);
}

}  // namespace flatc_rs
