#pragma once

#include "frames.hpp"
#include "output.hpp"

namespace comparison {
template <class T> struct Refused {
    T item;
    std::string cause;
};

template <class T> class Bounded {
  public:
    explicit Bounded(std::size_t limit) : limit_(limit) {}
    Bounded(const Bounded &) = delete;
    Bounded &operator=(const Bounded &) = delete;
    Bounded(Bounded &&) = default;
    Bounded &operator=(Bounded &&) = default;
    std::expected<void, Refused<T>> insert(T item) {
        if (items_.size() == limit_) {
            return std::unexpected(Refused<T>{std::move(item), "Policy"});
        }
        // Policy refusal is not native allocation refusal. bad_alloc propagates.
        items_.push_back(std::move(item));
        return {};
    }
    const std::vector<T> &items() const { return items_; }

  private:
    std::size_t limit_;
    std::vector<T> items_;
};

struct Row {
    std::uint8_t value;
    Bytes payload;
    explicit Row(const Record &record)
        : value(record.value), payload(record.payload.owned_copy()) {}
    Row(const Row &) = delete;
    Row &operator=(const Row &) = delete;
    Row(Row &&) = default;
    Row &operator=(Row &&) = default;
    Json json() const {
        return object({{"value", static_cast<int>(value)}, {"payload", numbers(payload)}});
    }
};

inline Json rows_json(const Bounded<Row> &rows) {
    Json::Array result;
    for (const auto &row : rows.items())
        result.push_back(row.json());
    return Json(std::move(result));
}

struct Stats {
    std::size_t accepted = 0, sum = 0;
};
struct Config {
    std::uint8_t minimum;
    bool enabled;
};
enum class Phase { before, accepted };
struct Audit {
    std::size_t calls = 0;
    void account(Stats &stats, const Config &config, Phase phase, std::uint8_t value) {
        ++calls;
        if (phase == Phase::accepted && config.enabled) {
            ++stats.accepted;
            stats.sum += value;
        }
    }
};
struct Report {
    std::size_t accepted, sum, checksum;
};
using ProcessError = std::variant<ReadError, Refused<Row>, WriteError>;

// The extracted helper reads a frame by reference; the caller retains its lease.
template <class Item, class Account, class Store>
std::expected<std::size_t, ProcessError> process_item(const Item &item, Stats &stats,
                                                      const Config &config, Account &account,
                                                      Store &target, Buffered &output) {
    auto record = item.decode();
    if (!record)
        return std::unexpected(ProcessError(record.error()));
    std::invoke(account, stats, config, Phase::before, record->value);
    auto inserted = target.insert(Row(*record));
    if (!inserted)
        return std::unexpected(ProcessError(std::move(inserted.error())));
    const std::array one{record->value};
    auto progress = write_all(output, one);
    if (progress.error)
        return std::unexpected(ProcessError(*progress.error));
    std::invoke(account, stats, config, Phase::accepted, record->value);
    std::size_t checksum = 0;
    for (std::size_t i = 0; i < record->payload.size(); ++i)
        checksum += record->payload.at(i);
    return checksum;
}

template <Source S, class Predicate, class Account, class Store>
std::expected<Report, ProcessError> process(S &source, Predicate &&select, Stats &stats,
                                            const Config &config, Account account, Store &target,
                                            Buffered &output) {
    std::size_t checksum = 0;
    while (true) {
        auto item = next_selected(source, select);
        if (!item)
            return std::unexpected(ProcessError(item.error()));
        if (!*item)
            return Report{stats.accepted, stats.sum, checksum};
        auto sum = process_item(**item, stats, config, account, target, output);
        if (!sum)
            return std::unexpected(std::move(sum.error()));
        checksum += *sum;
    }
}

template <Source S> class Processor {
  public:
    Processor(S source, Config config) : source_(std::move(source)), config_(config) {}
    const S &source() const { return source_; }
    auto run(Bounded<Row> &target, std::unique_ptr<Writer> sink) {
        return with_buffer(std::move(sink), [&](Buffered &output) {
            return process(
                source_,
                [minimum = config_.minimum](const Record &record) {
                    return record.kind == 1 && record.value >= minimum;
                },
                stats, config_, std::bind_front(&Audit::account, &audit), target, output);
        });
    }
    Stats stats;
    Audit audit;

  private:
    S source_;
    Config config_;
};
} // namespace comparison
