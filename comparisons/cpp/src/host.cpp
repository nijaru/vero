#include "host.hpp"
#include "records.hpp"
#include <algorithm>
#include <array>
#include <cerrno>
#include <fcntl.h>
#include <unistd.h>

namespace comparison {
class File {
  public:
    explicit File(const char *path) : fd_(::open(path, O_RDONLY)) {
        if (fd_ < 0)
            throw HostError{};
    }
    File(const File &) = delete;
    File &operator=(const File &) = delete;
    ~File() { ::close(fd_); }
    int get() const { return fd_; }

  private:
    int fd_;
};

Bytes read_input(int fd, std::optional<std::size_t> bound) {
    Bytes result;
    std::array<std::uint8_t, 8192> scratch;
    while (true) {
        const auto amount =
            bound ? std::min(scratch.size(), *bound + 1 - result.size()) : scratch.size();
        if (!amount)
            throw HostError{true};
        const auto n = ::read(fd, scratch.data(), amount);
        if (n < 0) {
            if (errno == EINTR)
                continue;
            throw HostError{};
        }
        if (!n)
            return result;
        result.insert(result.end(), scratch.begin(), scratch.begin() + n);
        if (bound && result.size() > *bound)
            throw HostError{true};
    }
}

Bytes read_file(const char *path) {
    File file(path);
    return read_input(file.get(), 1 << 20);
}

void write_host(int fd, std::span<const std::uint8_t> bytes) {
    while (!bytes.empty()) {
        const auto n = ::write(fd, bytes.data(), bytes.size());
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            throw HostError{};
        bytes = bytes.subspan(static_cast<std::size_t>(n));
    }
}

void write_host(int fd, std::string_view text) {
    write_host(fd, std::span(reinterpret_cast<const std::uint8_t *>(text.data()), text.size()));
}

static bool append_value(const Records &records, std::string_view key, Bytes &output) {
    auto entry = records.find(key);
    if (!entry)
        return false;
    entry->append_value(output);
    output.push_back('\n');
    return true;
}

int records_command(std::string_view command, const char *path, std::string_view key) {
    auto records = Records::parse(std::make_shared<Bytes>(read_file(path)));
    if (!records)
        throw records.error();
    Bytes output;
    if (command == "records") {
        const auto count = std::to_string(records->count()) + '\n';
        output.insert(output.end(), count.begin(), count.end());
        for (std::size_t i = 0; i < records->count(); ++i) {
            records->entry(i).append_key(output);
            output.push_back('\n');
        }
    } else if (command == "query") {
        if (!append_value(*records, key, output))
            return 3;
    } else if (command == "recover") {
        if (!append_value(*records, "a", output))
            return 3;
        auto bytes = std::move(*records).into_bytes();
        if (bytes->size() <= 2)
            throw HostError{};
        (*bytes)[2] = 'n';
        auto reparsed = Records::parse(std::move(bytes));
        if (!reparsed)
            throw reparsed.error();
        if (!append_value(*reparsed, "a", output))
            return 3;
    } else {
        throw HostError{};
    }
    write_host(STDOUT_FILENO, output);
    return 0;
}
} // namespace comparison
