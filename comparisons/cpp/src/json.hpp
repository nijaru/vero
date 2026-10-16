#pragma once

#include <cstdint>
#include <map>
#include <stdexcept>
#include <string>
#include <type_traits>
#include <variant>
#include <vector>

namespace comparison {
using Bytes = std::vector<std::uint8_t>;

// Observation-only JSON; no application decisions depend on serialized values.
class Json {
  public:
    using Array = std::vector<Json>;
    using Object = std::map<std::string, Json>;

    Json(bool value) : value_(value) {}
    Json(int value) : value_(static_cast<std::int64_t>(value)) {}
    Json(std::size_t value) : value_(static_cast<std::int64_t>(value)) {}
    Json(const char *value) : value_(std::string(value)) {}
    Json(std::string value) : value_(std::move(value)) {}
    Json(Array value) : value_(std::move(value)) {}
    Json(Object value) : value_(std::move(value)) {}

    std::string dump() const {
        return std::visit(
            [](const auto &value) -> std::string {
                using T = std::decay_t<decltype(value)>;
                if constexpr (std::is_same_v<T, bool>) {
                    return value ? "true" : "false";
                } else if constexpr (std::is_same_v<T, std::int64_t>) {
                    return std::to_string(value);
                } else if constexpr (std::is_same_v<T, std::string>) {
                    return quote(value);
                } else {
                    std::string result = std::is_same_v<T, Object> ? "{" : "[";
                    bool first = true;
                    for (const auto &item : value) {
                        if (!first)
                            result += ',';
                        first = false;
                        if constexpr (std::is_same_v<T, Object>) {
                            result += quote(item.first) + ':' + item.second.dump();
                        } else {
                            result += item.dump();
                        }
                    }
                    return result + (std::is_same_v<T, Object> ? '}' : ']');
                }
            },
            value_);
    }

  private:
    std::variant<bool, std::int64_t, std::string, Array, Object> value_;

    static std::string quote(const std::string &text) {
        constexpr char hex[] = "0123456789abcdef";
        std::string result = "\"";
        for (unsigned char ch : text) {
            if (ch == '"' || ch == '\\') {
                result += '\\';
                result += static_cast<char>(ch);
            } else if (ch < 32) {
                result += "\\u00";
                result += hex[ch >> 4];
                result += hex[ch & 15];
            } else {
                result += static_cast<char>(ch);
            }
        }
        return result + '"';
    }
};

inline Json object(Json::Object values) { return Json(std::move(values)); }
inline Json numbers(const Bytes &bytes) {
    Json::Array values;
    for (auto byte : bytes)
        values.emplace_back(static_cast<int>(byte));
    return Json(std::move(values));
}

inline void ensure(bool condition, const char *message) {
    if (!condition)
        throw std::logic_error(message);
}
} // namespace comparison
