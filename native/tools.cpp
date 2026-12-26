#include "tools.hpp"
#include "answer.hpp"

#include <capiocl.hpp>
#include <capiocl/configuration.h>
#include <capiocl/engine.h>
#include <capiocl/parser.h>
#include <capiocl/serializer.h>
#include <capio_cl_json_schemas.hpp>
#include <document.h>
#include <utils/runtime_configuration.hpp>

#include <cerrno>
#include <cstring>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <string_view>
#include <cstdlib>
#include <fcntl.h>
#include <sys/mman.h>
#include <system_error>
#include <unistd.h>

namespace {

/// A file in memory, for the functions that take the path of one. A configuration may hold a key:
/// it never reaches a disk.
class MemoryFile {
#ifdef __APPLE__
    // macOS has no file only in memory: a file that only the user may read, in their own temporary
    // folder, which is removed with the object. It is made before the descriptor, which needs it
    std::string _path;
    int _fd;

    static int _create(std::string &path) {
        const char *folder = getenv("TMPDIR");
        path               = std::string(folder != nullptr && *folder != 0 ? folder : "/tmp") + "/capio-XXXXXX";
        const int fd       = mkstemp(path.data());
        if (fd >= 0) {
            fcntl(fd, F_SETFD, FD_CLOEXEC);
        }
        return fd;
    }

  public:
    explicit MemoryFile(std::string_view content = {}) : _fd(_create(_path)) {
        if (_fd < 0) {
            throw std::system_error(errno, std::generic_category(), "mkstemp");
        }
#else
    int _fd;

  public:
    explicit MemoryFile(std::string_view content = {}) : _fd(memfd_create("capio", MFD_CLOEXEC)) {
        if (_fd < 0) {
            throw std::system_error(errno, std::generic_category(), "memfd_create");
        }
#endif
        while (!content.empty()) {
            const auto written = ::write(_fd, content.data(), content.size());
            if (written < 0) {
                const int error = errno;
                ::close(_fd);
                throw std::system_error(error, std::generic_category(), "write");
            }
            content.remove_prefix(written);
        }
    }
    ~MemoryFile() {
        ::close(_fd);
#ifdef __APPLE__
        ::unlink(_path.c_str());
#endif
    }
    MemoryFile(const MemoryFile &)            = delete;
    MemoryFile &operator=(const MemoryFile &) = delete;

#ifdef __APPLE__
    [[nodiscard]] std::string path() const { return _path; }
#else
    [[nodiscard]] std::string path() const { return "/proc/self/fd/" + std::to_string(_fd); }
#endif

    [[nodiscard]] std::string read() const {
        std::string text;
        char block[4096];
        for (ssize_t count; (count = ::pread(_fd, block, sizeof(block), text.size())) > 0;) {
            text.append(block, count);
        }
        return text;
    }

    /// `message` without the path, which says nothing to the user.
    [[nodiscard]] std::string clean(std::string message) const {
        const auto name = path();
        for (size_t at; !name.empty() && (at = message.find(name)) != std::string::npos;) {
            message.replace(at, name.size(), "file");
        }
        return message;
    }
};

/// As `answer`, for a `work` that reads the file with the content `text`.
template <typename Work>
char *answer_file(const char *text, const size_t length, bool *ok, Work work) {
    return answer(ok, [&] {
        const MemoryFile file(std::string_view(text, length));
        try {
            return work(file);
        } catch (const std::exception &error) {
            throw std::runtime_error(file.clean(error.what()));
        }
    });
}

/// Add `message`, about the rule of `path`, to `text`, a line for each thing that is wrong.
void describe(const jsoncons::jsonschema::validation_message &message, const std::string &path,
              std::string &text) {
    for (const auto &detail : message.details()) {
        describe(detail, path, text);
    }
    if (message.details().empty()) {
        const auto where = message.instance_location().string();
        text += (text.empty() ? "" : "\n") + path + (where.empty() ? "" : " " + where) + ": " +
                message.message();
    }
}

/// Why the latest version refuses the rules of the document `source`: the schema only tells which
/// one is wrong, so each is checked again, against the part of the schema about a rule.
std::string wrong_rules(const MemoryFile &source) {
    using jsoncons::json;
    const auto document = capiocl::document::load(source.path());
    if (!document.is_object() || !document.contains("graph") || !document["graph"].is_array()) {
        return {};
    }
    // the definition of a rule, as a schema of its own
    const auto whole    = json::parse(schema_v2);
    auto rule           = whole["definitions"]["rule"];
    rule["$schema"]     = whole["$schema"];
    rule["definitions"] = whole["definitions"];
    const auto schema = jsoncons::jsonschema::make_json_schema(rule);

    std::string text;
    for (const auto &item : document["graph"].array_range()) {
        if (!item.is_object()) {
            continue;
        }
        for (const auto &member : item.object_range()) {
            schema.validate(member.value(), [&](const auto &message) {
                describe(message, std::string(member.key()), text);
                return jsoncons::jsonschema::walk_result::advance;
            });
        }
    }
    return text;
}

std::string rewrite(const MemoryFile &source) {
    using capiocl::parser::Parser;
    const auto version = Parser::getDeclaredVersion(source.path());
    // parse() tells that the schema is not respected, but not where
    if (std::string reason; !Parser::validate(source.path(), version, &reason)) {
        const auto details = version == capiocl::CAPIO_CL_VERSION::V2 ? wrong_rules(source) : "";
        throw std::runtime_error(details.empty() ? reason : details);
    }
    // Nothing runs: the monitors and the API are off, and the TOML file that the document may name
    // is not read, only kept
    const capiocl::configuration::CapioClConfiguration configuration(
        std::unordered_map<std::string, std::string>{
            {"capiocl.config_path", source.path()},
            {"capiocl.load_configuration_file", "false"},
            {"capiocl.dynamic_api.enabled", "false"},
            {"capiocl.monitor.mcast.enabled", "false"},
            {"capiocl.monitor.filesystem.enabled", "false"}});
    const std::unique_ptr<capiocl::engine::Engine> engine(Parser::parse(configuration));

    const MemoryFile written;
    capiocl::serializer::Serializer::dump(*engine, written.path());

    jsoncons::json result;
    result["version"]  = version;
    result["document"] = capiocl::document::load(written.path());
    result["yaml"]     = written.read();
    return result.to_string();
}

} // namespace

char *capio_tools_workflow(const char *text, const size_t length, bool *ok) {
    return answer_file(text, length, ok, rewrite);
}

char *capio_tools_configuration_template(bool *ok) {
    return answer(ok, [] {
        std::ostringstream text;
        RuntimeConfiguration::writeTemplate(text);
        return text.str();
    });
}

char *capio_tools_configuration(const char *text, const size_t length, const char *overrides,
                                const size_t overrides_length, bool *ok) {
    return answer_file(text, length, ok, [&](const MemoryFile &file) {
        std::ostringstream resolved;
        RuntimeConfiguration(file.path(), split(overrides, overrides_length)).write(resolved);
        return resolved.str();
    });
}

void capio_tools_free(char *text) { std::free(text); }
