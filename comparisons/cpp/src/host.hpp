#pragma once
#include "json.hpp"
#include <optional>
#include <span>
#include <string_view>

namespace comparison {
struct HostError {
    bool too_large = false;
};
Bytes read_input(int fd, std::optional<std::size_t> bound = {});
Bytes read_file(const char *path);
void write_host(int fd, std::span<const std::uint8_t> bytes);
void write_host(int fd, std::string_view text);
int records_command(std::string_view command, const char *path, std::string_view key);
} // namespace comparison
