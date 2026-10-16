#include "output.hpp"
#include <algorithm>

namespace comparison {
Progress write_all(Writer &writer, std::span<const std::uint8_t> input) {
    std::size_t done = 0;
    while (done < input.size()) {
        auto step = writer.write_some(input.subspan(done));
        ensure(step.accepted <= input.size() - done, "invalid writer progress");
        done += step.accepted;
        if (step.error)
            return {done, step.error};
        if (!step.accepted)
            return {done, WriteError{WriteCode::no_progress}};
    }
    return {done};
}

Progress Memory::write_some(std::span<const std::uint8_t> input) {
    if (input.empty())
        return {0};
    if (allowance_ == 0) {
        allowance_.reset();
        return {0, WriteError{WriteCode::refused}};
    }
    const auto n = std::min(
        {input.size(), capacity_ - state_->output.size(), allowance_.value_or(input.size())});
    if (!n)
        return {0, WriteError{WriteCode::no_space}};
    state_->output.insert(state_->output.end(), input.begin(), input.begin() + n);
    if (allowance_)
        *allowance_ -= n;
    return {n};
}

std::optional<WriteError> Memory::flush() {
    ++state_->flushes;
    if (flush_failures_) {
        --flush_failures_;
        return WriteError{WriteCode::downstream};
    }
    return {};
}

Progress PrefixError::write_some(std::span<const std::uint8_t> input) {
    if (armed_ && !input.empty()) {
        armed_ = false;
        auto step = sink_->write_some(input.first(1));
        if (!step.error)
            step.error = WriteError{WriteCode::refused};
        return step;
    }
    return sink_->write_some(input);
}

Progress Buffered::drain() {
    auto step = write_all(*sink_, pending_);
    pending_.erase(pending_.begin(), pending_.begin() + step.accepted);
    return step;
}

Progress Buffered::write_some(std::span<const std::uint8_t> input) {
    if (input.empty())
        return {0};
    if (pending_.size() == 2) {
        auto step = drain();
        if (step.error) {
            step.error->drained = step.accepted;
            return {0, step.error}; // old pending progress is not NEW input
        }
    }
    const auto n = std::min(input.size(), 2 - pending_.size());
    pending_.insert(pending_.end(), input.begin(), input.begin() + n);
    return {n};
}

std::optional<WriteError> Buffered::flush() {
    auto step = drain();
    if (step.error) {
        step.error->drained = step.accepted;
        return step.error;
    }
    return sink_->flush(); // also required when pending was already empty
}

std::expected<std::unique_ptr<Writer>, CompletionError> finish(std::unique_ptr<Buffered> output) {
    if (auto error = output->flush()) {
        return std::unexpected(CompletionError{std::move(output), *error});
    }
    return std::move(*output).take_sink();
}
} // namespace comparison
