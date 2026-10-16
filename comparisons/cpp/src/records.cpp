#include "records.hpp"
#include <algorithm>

namespace comparison {
bool Entry::key_is(std::string_view key) const {
    return key.size() == equals_ - start_ &&
           std::equal(key.begin(), key.end(), input_->begin() + start_);
}

void Entry::append_key(Bytes &output) const {
    output.insert(output.end(), input_->begin() + start_, input_->begin() + equals_);
}

void Entry::append_value(Bytes &output) const {
    output.insert(output.end(), input_->begin() + equals_ + 1, input_->begin() + end_);
}

static bool key_byte(std::uint8_t byte) {
    return (byte >= 'a' && byte <= 'z') || (byte >= 'A' && byte <= 'Z') ||
           (byte >= '0' && byte <= '9') || byte == '_';
}

std::expected<Records, ParseError> Records::parse(std::shared_ptr<Bytes> input) {
    // Callers transfer their mutable owner. Entry only exports const ownership.
    ensure(input && input.use_count() == 1, "parse requires exclusive input owner");
    Records records(std::move(input));
    std::size_t start = 0;
    std::optional<std::size_t> equals;
    for (std::size_t i = 0; i < records.input_->size(); ++i) {
        const auto byte = (*records.input_)[i];
        if (byte == '\n') {
            if (!equals)
                return std::unexpected(ParseError{"missing equals", start});
            records.spans_.push_back({start, *equals, i});
            start = i + 1;
            equals.reset();
        } else if (!equals) {
            if (byte == '=' && i > start)
                equals = i;
            else if (!key_byte(byte))
                return std::unexpected(ParseError{"invalid byte", i});
        } else if (byte < 32 || byte > 126) {
            return std::unexpected(ParseError{"invalid byte", i});
        }
    }
    if (start != records.input_->size()) {
        return std::unexpected(ParseError{"missing newline", records.input_->size()});
    }
    return records;
}

Entry Records::entry(std::size_t index) const {
    const auto span = spans_.at(index);
    return Entry(input_, span.start, span.equals, span.end);
}

std::optional<Entry> Records::find(std::string_view key) const {
    for (std::size_t i = 0; i < count(); ++i) {
        auto item = entry(i);
        if (item.key_is(key))
            return item;
    }
    return std::nullopt;
}

std::shared_ptr<Bytes> Records::into_bytes() && {
    ensure(input_ && input_.use_count() == 1, "recover with live entry");
    spans_.clear();
    return std::move(input_);
}
} // namespace comparison
