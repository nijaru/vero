#include "frames.hpp"
#include <exception>

namespace comparison {
const char *name(ReadError error) {
    switch (error) {
    case ReadError::no_buffer:
        return "NoBuffer";
    case ReadError::too_long:
        return "TooLong";
    case ReadError::truncated:
        return "Truncated";
    case ReadError::wrong_length:
        return "WrongLength";
    }
    std::terminate();
}

std::expected<std::optional<Frame>, ReadError> Framed::next() {
    if (cursor_ == input_.size())
        return std::nullopt;
    const auto length = input_[cursor_++];
    auto lease = pool_->checkout();
    if (!lease)
        return std::unexpected(lease.error());
    if (length > 4)
        return std::unexpected(ReadError::too_long);
    if (length > input_.size() - cursor_)
        return std::unexpected(ReadError::truncated);
    for (std::size_t i = 0; i < length; ++i)
        lease->set(i, input_[cursor_ + i]);
    cursor_ += length;
    ++frames_;
    return Frame(std::move(*lease), length);
}
} // namespace comparison
