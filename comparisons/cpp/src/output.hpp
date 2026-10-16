#pragma once

#include "json.hpp"
#include <expected>
#include <functional>
#include <memory>
#include <optional>
#include <span>

namespace comparison {
enum class WriteCode { refused, no_space, no_progress, downstream };
struct WriteError {
    WriteCode code;
    std::size_t drained = 0;
};
struct Progress {
    std::size_t accepted;
    std::optional<WriteError> error = std::nullopt;
};

class Writer {
  public:
    Writer() = default;
    Writer(const Writer &) = delete;
    Writer &operator=(const Writer &) = delete;
    virtual ~Writer() = default; // destruction never flushes
    virtual Progress write_some(std::span<const std::uint8_t> input) = 0;
    virtual std::optional<WriteError> flush() = 0;
};

Progress write_all(Writer &writer, std::span<const std::uint8_t> input);

struct MemoryState {
    Bytes output;
    std::size_t flushes = 0;
};

class Memory final : public Writer {
  public:
    explicit Memory(std::shared_ptr<MemoryState> state, std::optional<std::size_t> allowance = {},
                    std::size_t flush_failures = 0, std::size_t capacity = 8)
        : state_(std::move(state)), allowance_(allowance), flush_failures_(flush_failures),
          capacity_(capacity) {}
    Progress write_some(std::span<const std::uint8_t> input) override;
    std::optional<WriteError> flush() override;

  private:
    std::shared_ptr<MemoryState> state_;
    std::optional<std::size_t> allowance_;
    std::size_t flush_failures_, capacity_;
};

class PrefixError final : public Writer {
  public:
    explicit PrefixError(std::unique_ptr<Writer> sink) : sink_(std::move(sink)) {}
    Progress write_some(std::span<const std::uint8_t> input) override;
    std::optional<WriteError> flush() override { return sink_->flush(); }

  private:
    std::unique_ptr<Writer> sink_;
    bool armed_ = true;
};

class Buffered final : public Writer {
  public:
    explicit Buffered(std::unique_ptr<Writer> sink) : sink_(std::move(sink)) {}
    Buffered(const Buffered &) = delete;
    Buffered &operator=(const Buffered &) = delete;
    Progress write_some(std::span<const std::uint8_t> input) override;
    std::optional<WriteError> flush() override;
    const Bytes &pending() const { return pending_; }
    std::unique_ptr<Writer> take_sink() && { return std::move(sink_); }

  private:
    Progress drain();
    std::unique_ptr<Writer> sink_;
    Bytes pending_;
};

struct CompletionError {
    std::unique_ptr<Buffered> output;
    WriteError cause;
};
std::expected<std::unique_ptr<Writer>, CompletionError> finish(std::unique_ptr<Buffered> output);

template <class T> struct Completed {
    T value;
    std::unique_ptr<Writer> sink;
};

template <class Body> auto with_buffer(std::unique_ptr<Writer> sink, Body &&body) {
    using BodyResult = std::invoke_result_t<Body, Buffered &>;
    using T = typename BodyResult::value_type;
    using E = typename BodyResult::error_type;
    using Error = std::variant<E, CompletionError>;
    using Result = std::expected<Completed<T>, Error>;
    auto output = std::make_unique<Buffered>(std::move(sink));
    auto value = std::invoke(std::forward<Body>(body), *output);
    if (!value) {
        // Discard buffered bytes. Neither this nor Writer's destructor flushes.
        return Result(std::unexpected(Error(std::in_place_index<0>, std::move(value.error()))));
    }
    auto completed = finish(std::move(output));
    if (!completed) {
        // Local value's RAII destructor disposes resource-bearing success.
        return Result(std::unexpected(Error(std::in_place_index<1>, std::move(completed.error()))));
    }
    return Result(Completed<T>{std::move(*value), std::move(*completed)});
}
} // namespace comparison
