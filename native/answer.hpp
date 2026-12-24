#ifndef CAPIO_TOOLS_ANSWER_HPP
#define CAPIO_TOOLS_ANSWER_HPP

#include <cstdlib>
#include <cstring>
#include <exception>
#include <iostream>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>

/// CAPIO-CL and CAPIO tell on the standard output what they do: capio-tools has its own there.
inline void quiet() {
    static std::once_flag once;
    std::call_once(once, [] { std::cout.rdbuf(nullptr); });
}

inline char *copy(const std::string &text) {
    auto *result = static_cast<char *>(std::malloc(text.size() + 1));
    if (result != nullptr) {
        std::memcpy(result, text.c_str(), text.size() + 1);
    }
    return result;
}

/// Run `work`, and return its text or what it threw.
template <typename Work> char *answer(bool *ok, Work work) {
    quiet();
    *ok = false;
    try {
        char *text = copy(work());
        *ok        = true;
        return text;
    } catch (const std::exception &error) {
        return copy(error.what());
    } catch (...) {
        return copy("unknown error");
    }
}

/// The strings of a list where a NUL ends each.
inline std::vector<std::string> split(const char *text, const size_t length) {
    std::vector<std::string> list;
    for (std::string_view rest(text, length); !rest.empty();) {
        const auto end = rest.find('\0');
        list.emplace_back(rest.substr(0, end));
        rest.remove_prefix(end == std::string_view::npos ? rest.size() : end + 1);
    }
    return list;
}

#endif // CAPIO_TOOLS_ANSWER_HPP
