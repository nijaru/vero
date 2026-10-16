#pragma once

#include "json.hpp"
#include <array>
#include <concepts>
#include <expected>
#include <functional>
#include <memory>
#include <optional>

namespace comparison {
enum class ReadError { no_buffer, too_long, truncated, wrong_length };
const char *name(ReadError error);

struct Scratch {
    std::array<std::uint8_t, 4> bytes{};
    std::size_t generation = 0;
    bool checked_out = false;
};

class ByteView {
  public:
    ByteView(std::shared_ptr<const Scratch> storage, std::size_t length)
        : storage_(std::move(storage)), generation_(storage_->generation), length_(length) {}
    bool valid() const { return storage_->checked_out && storage_->generation == generation_; }
    std::size_t size() const { return length_; }
    std::uint8_t at(std::size_t index) const {
        ensure(valid() && index < length_, "expired frame view");
        return storage_->bytes.at(index);
    }
    Bytes owned_copy() const {
        Bytes result;
        for (std::size_t i = 0; i < size(); ++i)
            result.push_back(at(i));
        return result;
    }

  private:
    std::shared_ptr<const Scratch> storage_;
    std::size_t generation_, length_;
};

struct PoolState {
    std::shared_ptr<Scratch> storage;
    bool available = true;
    bool closed = false;
    std::size_t checkouts = 0, returns = 0;
};

class Pool;
class Lease {
  public:
    Lease(const Lease &) = delete;
    Lease &operator=(const Lease &) = delete;
    Lease(Lease &&other) noexcept : state_(std::move(other.state_)) {}
    Lease &operator=(Lease &&other) noexcept {
        if (this != &other) {
            release();
            state_ = std::move(other.state_);
        }
        return *this;
    }
    ~Lease() { release(); }

    const Scratch *identity() const {
        ensure(state_ != nullptr, "moved lease");
        return state_->storage.get();
    }
    ByteView view(std::size_t length) const {
        ensure(state_ != nullptr, "moved lease");
        return ByteView(state_->storage, length);
    }
    void set(std::size_t index, std::uint8_t value) const {
        ensure(state_ != nullptr, "moved lease");
        state_->storage->bytes.at(index) = value;
    }

  private:
    friend class Pool;
    explicit Lease(std::shared_ptr<PoolState> state) : state_(std::move(state)) {}
    void release() noexcept {
        if (state_) {
            state_->storage->checked_out = false;
            state_->available = true;
            ++state_->returns;
            state_.reset();
        }
    }
    std::shared_ptr<PoolState> state_;
};

class Pool {
  public:
    explicit Pool(std::shared_ptr<Scratch> storage)
        : state_(std::make_shared<PoolState>(std::move(storage))) {}
    Pool(const Pool &) = delete;
    Pool &operator=(const Pool &) = delete;

    std::expected<Lease, ReadError> checkout() {
        if (!state_->available || state_->closed)
            return std::unexpected(ReadError::no_buffer);
        state_->available = false;
        state_->storage->checked_out = true;
        ++state_->storage->generation;
        ++state_->checkouts;
        return Lease(state_);
    }
    void close() {
        ensure(state_->available && !state_->closed, "closing occupied/closed pool");
        state_->storage.reset();
        state_->closed = true;
    }
    std::size_t checkouts() const { return state_->checkouts; }
    std::size_t returns() const { return state_->returns; }

  private:
    std::shared_ptr<PoolState> state_;
};

struct Record {
    std::uint8_t kind, value;
    ByteView payload;
};

class Frame {
  public:
    Frame(Lease lease, std::size_t length) : lease_(std::move(lease)), length_(length) {}
    std::expected<Record, ReadError> decode() const {
        if (length_ != 2)
            return std::unexpected(ReadError::wrong_length);
        auto view = lease_.view(length_);
        return Record{view.at(0), view.at(1), std::move(view)};
    }

  private:
    Lease lease_;
    std::size_t length_;
};

class Framed {
  public:
    using item_type = Frame;
    Framed(Bytes input, std::shared_ptr<Pool> pool)
        : input_(std::move(input)), pool_(std::move(pool)) {}
    Framed(const Framed &) = delete;
    Framed &operator=(const Framed &) = delete;
    Framed(Framed &&) = default;
    Framed &operator=(Framed &&) = default;
    std::expected<std::optional<Frame>, ReadError> next();
    std::size_t cursor() const { return cursor_; }
    std::size_t frames() const { return frames_; }

  private:
    Bytes input_;
    std::shared_ptr<Pool> pool_; // source safely retains the pool, even if its caller leaves
    std::size_t cursor_ = 0, frames_ = 0;
};

template <class S>
concept Source = requires(S &source, const typename S::item_type &item) {
    {
        source.next()
    } -> std::same_as<std::expected<std::optional<typename S::item_type>, ReadError>>;
    { item.decode() } -> std::same_as<std::expected<Record, ReadError>>;
};

template <Source S, class Predicate>
std::expected<std::optional<typename S::item_type>, ReadError> next_selected(S &source,
                                                                             Predicate &&select) {
    while (true) {
        auto next = source.next();
        if (!next)
            return std::unexpected(next.error());
        if (!*next)
            return std::nullopt;
        auto record = (**next).decode();
        if (!record)
            return std::unexpected(record.error());
        if (std::invoke(select, *record))
            return std::move(*next);
        // Rejected frame and its lease die before retrying the source.
    }
}
} // namespace comparison
