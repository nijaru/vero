#include "drivers.hpp"

namespace comparison {
static bool reusable(Pool &pool) { return pool.checkout().has_value(); }

static void set_sentinel(Pool &pool) {
    auto lease = pool.checkout();
    ensure(lease.has_value(), "sentinel checkout");
    lease->set(3, 99);
}

static bool check_sentinel(Pool &pool) {
    auto lease = pool.checkout();
    ensure(lease.has_value(), "sentinel checkout");
    return lease->view(4).at(3) == 99;
}

static Json pipeline_records(const std::string &name, Bytes input) {
    auto backing = std::make_shared<Scratch>();
    auto pool = std::make_shared<Pool>(backing);
    Framed source(std::move(input), pool);
    Processor processor(std::move(source),
                        Config{static_cast<std::uint8_t>(name == "threshold" ? 20 : 10), true});
    Bounded<Row> rows(name == "refused_item" ? 1 : 8);
    auto memory = std::make_shared<MemoryState>();
    auto completed = processor.run(rows, std::make_unique<Memory>(memory));
    if (completed) {
        ensure(name == "success" || name == "threshold", "expected pipeline error");
        const auto &report = completed->value;
        set_sentinel(*pool);
        const auto reused = check_sentinel(*pool);
        pool->close();
        return object({
            {"accepted", report.accepted},
            {"sum", report.sum},
            {"checksum", report.checksum},
            {"audit_calls", processor.audit.calls},
            {"frames", processor.source().frames()},
            {"rows", rows_json(rows)},
            {"output", numbers(memory->output)},
            {"flushes", memory->flushes},
            {"reused", reused},
            {"backing", static_cast<int>(backing->bytes[3])},
            {"checkouts", pool->checkouts()},
            {"returns", pool->returns()},
        });
    }
    auto *body_error = std::get_if<ProcessError>(&completed.error());
    ensure(body_error, "unexpected completion failure");
    if (auto *refusal = std::get_if<Refused<Row>>(body_error)) {
        ensure(name == "refused_item", "unexpected row refusal");
        return object({
            {"error", refusal->cause},
            {"refused", refusal->item.json()},
            {"rows", rows_json(rows)},
            {"accepted", processor.stats.accepted},
            {"sum", processor.stats.sum},
            {"audit_calls", processor.audit.calls},
            {"output", numbers(memory->output)},
            {"pool_reusable", reusable(*pool)},
        });
    }
    const auto *read_error = std::get_if<ReadError>(body_error);
    ensure(read_error && name != "success" && name != "threshold", "unexpected pipeline error");
    return object({
        {"error", comparison::name(*read_error)},
        {"cursor", processor.source().cursor()},
        {"rows", rows_json(rows)},
        {"output", numbers(memory->output)},
        {"pool_reusable", reusable(*pool)},
    });
}

static std::pair<bool, const Scratch *> mutate_refused(Pool &pool) {
    auto lease = pool.checkout();
    ensure(lease.has_value(), "refusal checkout");
    const auto *identity = lease->identity();
    Bounded<Lease> target(0);
    auto result = target.insert(std::move(*lease));
    ensure(!result, "expected lease refusal");
    auto &actual = result.error().item;
    actual.set(0, 7);
    return {actual.identity() == identity, actual.identity()};
}

static Json borrowed_refusal() {
    auto backing = std::make_shared<Scratch>();
    Pool pool(backing);
    const auto [identity, address] = mutate_refused(pool);
    auto again = pool.checkout();
    ensure(again.has_value(), "refused lease was not returned");
    return object({{"refused_identity", identity},
                   {"reused", again->identity() == address},
                   {"value", static_cast<int>(again->view(4).at(0))}});
}

static Json retry_output(const std::string &name) {
    auto memory = std::make_shared<MemoryState>();
    std::optional<std::size_t> allowance =
        name == "partial_write_retry" ? std::optional<std::size_t>(1) : std::nullopt;
    std::unique_ptr<Writer> sink =
        std::make_unique<Memory>(memory, allowance, name == "empty_buffer_retries_flush" ? 1 : 0);
    if (name == "error_with_prefix_retry")
        sink = std::make_unique<PrefixError>(std::move(sink));
    auto output = std::make_unique<Buffered>(std::move(sink));
    const std::array<std::uint8_t, 2> bytes{10, 20};
    ensure(!write_all(*output, bytes).error, "initial write");
    auto attempt = finish(std::move(output));
    ensure(!attempt, "expected completion failure");
    const auto accepted = memory->output.size();
    const auto pending = numbers(attempt.error().output->pending()); // observation snapshot
    auto retry = finish(std::move(attempt.error().output));
    ensure(retry.has_value(), "retry completion");
    return object({{"accepted_before_retry", accepted},
                   {"pending_before_retry", pending},
                   {"output", numbers(memory->output)},
                   {"flushes", memory->flushes}});
}

static Json completion_failure() {
    auto destroyed = std::make_shared<DestructionCount>();
    auto memory = std::make_shared<MemoryState>();
    auto result = with_buffer(std::make_unique<Memory>(memory, std::nullopt, 1),
                              [&](Buffered &output) -> std::expected<Guard, WriteError> {
                                  const std::array<std::uint8_t, 1> bytes{9};
                                  auto progress = write_all(output, bytes);
                                  if (progress.error)
                                      return std::unexpected(*progress.error);
                                  return Guard(destroyed);
                              });
    ensure(!result, "expected completion failure");
    auto *failure = std::get_if<CompletionError>(&result.error());
    ensure(failure, "expected finish error");
    return object({{"output", numbers(memory->output)},
                   {"destroyed", destroyed->value},
                   {"flushes", memory->flushes},
                   {"pending", numbers(failure->output->pending())}});
}

Json run_pipeline(const std::string &name, Bytes input) {
    if (name == "success" || name == "threshold" || name == "refused_item" ||
        name == "parse_error_returns_buffer" || name == "too_long_returns_buffer" ||
        name == "truncated_returns_buffer")
        return pipeline_records(name, std::move(input));
    if (name == "borrowed_refusal")
        return borrowed_refusal();
    if (name == "partial_write_retry" || name == "error_with_prefix_retry" ||
        name == "empty_buffer_retries_flush")
        return retry_output(name);
    if (name == "completion_failure_destroys_success")
        return completion_failure();
    throw std::invalid_argument("unknown pipeline case");
}
} // namespace comparison
