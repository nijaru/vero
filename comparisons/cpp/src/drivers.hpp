#pragma once
#include "processing.hpp"

namespace comparison {
Json run_pipeline(const std::string &name, Bytes input);

struct DestructionCount {
    std::size_t value = 0;
};
class Guard {
  public:
    explicit Guard(std::shared_ptr<DestructionCount> count) : count_(std::move(count)) {}
    Guard(const Guard &) = delete;
    Guard &operator=(const Guard &) = delete;
    Guard(Guard &&) noexcept = default;
    Guard &operator=(Guard &&) = delete;
    ~Guard() {
        if (count_)
            ++count_->value;
    }

  private:
    std::shared_ptr<DestructionCount> count_;
};
} // namespace comparison
