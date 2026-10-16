#pragma once

#include "json.hpp"
#include <expected>
#include <memory>
#include <optional>
#include <string_view>

namespace comparison {
struct ParseError {
    std::string reason;
    std::size_t offset;
};

// The entry shares the immutable owner, not just a potentially dangling span.
class Entry {
  public:
    Entry(std::shared_ptr<const Bytes> input, std::size_t start, std::size_t equals,
          std::size_t end)
        : input_(std::move(input)), start_(start), equals_(equals), end_(end) {}

    bool key_is(std::string_view key) const;
    void append_key(Bytes &output) const;
    void append_value(Bytes &output) const;

  private:
    std::shared_ptr<const Bytes> input_;
    std::size_t start_, equals_, end_;
};

class Records {
  public:
    Records(const Records &) = delete;
    Records &operator=(const Records &) = delete;
    Records(Records &&) = default;
    Records &operator=(Records &&) = default;

    static std::expected<Records, ParseError> parse(std::shared_ptr<Bytes> input);
    std::size_t count() const { return spans_.size(); }
    Entry entry(std::size_t index) const;
    std::optional<Entry> find(std::string_view key) const;
    std::shared_ptr<Bytes> into_bytes() &&;

  private:
    struct Span {
        std::size_t start, equals, end;
    };
    std::shared_ptr<Bytes> input_;
    std::vector<Span> spans_;
    explicit Records(std::shared_ptr<Bytes> input) : input_(std::move(input)) {}
};
} // namespace comparison
