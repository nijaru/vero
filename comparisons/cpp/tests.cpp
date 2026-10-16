#include "src/drivers.hpp"
#include "src/records.hpp"
#include <iostream>
#include <type_traits>

using namespace comparison;

static_assert(!std::is_copy_constructible_v<Lease>);
static_assert(!std::is_copy_constructible_v<Frame>);
static_assert(!std::is_copy_constructible_v<Guard>);
static_assert(!std::is_copy_constructible_v<Records>);
static_assert(!std::is_copy_constructible_v<Memory>);
static_assert(!std::is_copy_constructible_v<CompletionError>);

static void lease_controls() {
    auto backing = std::make_shared<Scratch>();
    Pool pool(backing);
    std::optional<ByteView> old;
    const Scratch *identity;
    {
        auto lease = pool.checkout();
        ensure(lease.has_value(), "checkout");
        ensure(!pool.checkout(), "second checkout blocked");
        old = lease->view(4);
        identity = lease->identity();
        Bounded<Lease> store(0);
        auto result = store.insert(std::move(*lease));
        ensure(!result && result.error().cause == "Policy", "lease refusal");
        auto &actual = result.error().item;
        ensure(actual.identity() == identity, "actual refused resource");
        actual.set(0, 7);
    }
    ensure(!old->valid(), "old view invalid after return with storage alive");
    {
        auto again = pool.checkout();
        ensure(again && again->identity() == identity, "same backing checked out");
        again->set(0, 99);
        ensure(!old->valid() && backing->bytes[0] == 99, "stale generation rejected");
        try {
            (void)old->at(0);
            throw std::runtime_error("stale view access accepted");
        } catch (const std::logic_error &) {
        }
    }
    ensure(pool.checkouts() == 2 && pool.returns() == 2, "lease balance");
    pool.close();
    ensure(backing->bytes[0] == 99, "backing alive after pool close");

    // A frame safely outlives its source/pool handles. The lease owns pool state.
    std::optional<Frame> held;
    {
        auto short_pool = std::make_shared<Pool>(std::make_shared<Scratch>());
        Framed source(Bytes{2, 1, 42}, short_pool);
        auto next = source.next();
        ensure(next && *next, "frame read");
        held = std::move(*next);
    }
    auto record = held->decode();
    ensure(record && record->value == 42, "frame retains safe backing lifetime");
}

class Scripted final : public Writer {
  public:
    explicit Scripted(std::vector<Progress> steps) : steps_(std::move(steps)) {}
    Progress write_some(std::span<const std::uint8_t> input) override {
        const auto step = steps_.at(calls++);
        output.insert(output.end(), input.begin(), input.begin() + step.accepted);
        return step;
    }
    std::optional<WriteError> flush() override { return {}; }
    Bytes output;
    std::size_t calls = 0;

  private:
    std::vector<Progress> steps_;
};

static void progress_controls() {
    Scripted scripted({Progress{1}, Progress{1, WriteError{WriteCode::refused}}});
    const std::array<std::uint8_t, 4> bytes{10, 20, 30, 40};
    const auto combined = write_all(scripted, bytes);
    ensure(combined.accepted == 2 && combined.error && combined.error->code == WriteCode::refused,
           "cumulative earlier success and same-call error prefix");
    ensure(scripted.output == Bytes({10, 20}), "only prefix written");

    Scripted zero({Progress{0}});
    const auto stopped = write_all(zero, bytes);
    ensure(stopped.accepted == 0 && stopped.error &&
               stopped.error->code == WriteCode::no_progress && zero.calls == 1,
           "zero progress terminates");

    auto memory = std::make_shared<MemoryState>();
    Buffered output(std::make_unique<PrefixError>(std::make_unique<Memory>(memory)));
    ensure(!write_all(output, std::span(bytes).first(2)).error, "initial fill");
    const auto refused = output.write_some(std::span(bytes).last(2));
    ensure(refused.accepted == 0 && refused.error && refused.error->drained == 1,
           "no NEW input on drain failure");
    ensure(memory->output == Bytes{10} && output.pending() == Bytes{20},
           "exact old suffix retained");
    ensure(!write_all(output, std::span(bytes).last(2)).error, "retry new input");
    ensure(!output.flush() && memory->output == Bytes({10, 20, 30, 40}),
           "no replay or lost suffix");
}

struct Lifetime {
    std::size_t destroyed = 0, flushes = 0;
};
class TrackedSink final : public Writer {
  public:
    explicit TrackedSink(std::shared_ptr<Lifetime> state) : state_(std::move(state)) {}
    ~TrackedSink() override { ++state_->destroyed; }
    Progress write_some(std::span<const std::uint8_t>) override {
        return {0, WriteError{WriteCode::refused}};
    }
    std::optional<WriteError> flush() override {
        ++state_->flushes;
        return WriteError{WriteCode::downstream};
    }

  private:
    std::shared_ptr<Lifetime> state_;
};

static void completion_controls() {
    auto lifetime = std::make_shared<Lifetime>();
    auto destroyed = std::make_shared<DestructionCount>();
    {
        auto result = with_buffer(std::make_unique<TrackedSink>(lifetime),
                                  [&](Buffered &buffer) -> std::expected<Guard, WriteError> {
                                      const std::array<std::uint8_t, 1> bytes{7};
                                      ensure(!write_all(buffer, bytes).error, "body buffered");
                                      return Guard(destroyed);
                                  });
        ensure(!result && destroyed->value == 1, "dispose success on completion error");
        auto *failure = std::get_if<CompletionError>(&result.error());
        ensure(failure && failure->output->pending() == Bytes{7}, "actual live pending buffer");
        ensure(lifetime->destroyed == 0 && lifetime->flushes == 0, "error retains owned sink");
    }
    ensure(lifetime->destroyed == 1 && lifetime->flushes == 0, "drop error releases without flush");

    auto memory = std::make_shared<MemoryState>();
    auto output = std::make_unique<Buffered>(std::make_unique<Memory>(memory, 1));
    const auto *identity = output.get();
    const std::array<std::uint8_t, 2> bytes{10, 20};
    ensure(!write_all(*output, bytes).error, "fill before finish");
    auto first = finish(std::move(output));
    ensure(!first && first.error().output.get() == identity, "error holds same output object");
    ensure(first.error().output->pending() == Bytes{20}, "completion retains suffix");
    auto retry = finish(std::move(first.error().output));
    ensure(retry && memory->output == Bytes({10, 20}), "retry consumes same held buffer");

    auto discarded = std::make_shared<MemoryState>();
    auto failed = with_buffer(std::make_unique<Memory>(discarded),
                              [&](Buffered &buffer) -> std::expected<Guard, WriteError> {
                                  const std::array<std::uint8_t, 1> one{9};
                                  ensure(!write_all(buffer, one).error, "body pending");
                                  return std::unexpected(WriteError{WriteCode::refused});
                              });
    ensure(!failed && std::holds_alternative<WriteError>(failed.error()), "body error retained");
    ensure(discarded->output.empty() && discarded->flushes == 0, "no flush on body failure");
}

static void records_controls() {
    auto bytes = std::make_shared<Bytes>(Bytes{'a', '=', 'o', 'l', 'd', '\n'});
    const auto *identity = bytes->data();
    auto records = Records::parse(std::move(bytes));
    ensure(records.has_value(), "parse");
    {
        auto view = records->find("a");
        ensure(view.has_value(), "find");
        try {
            (void)std::move(*records).into_bytes();
            throw std::runtime_error("recovery with live view accepted");
        } catch (const std::logic_error &) {
        }
        Bytes value;
        view->append_value(value);
        ensure(value == Bytes({'o', 'l', 'd'}), "failed recovery leaves entry alive");
    }
    auto recovered = std::move(*records).into_bytes();
    ensure(recovered->data() == identity, "recovery does not copy input");
    (*recovered)[2] = 'n';
    auto reparsed = Records::parse(std::move(recovered));
    ensure(reparsed.has_value(), "reparse");
    auto entry = reparsed->find("a");
    ensure(entry.has_value(), "find after reparse");
    Bytes value;
    entry->append_value(value);
    ensure(value == Bytes({'n', 'l', 'd'}), "mutate recovered owner and reparse");
}

int main() {
    try {
        lease_controls();
        progress_controls();
        completion_controls();
        records_controls();
        std::cout << "C++ focused controls passed\n";
        return 0;
    } catch (const std::exception &error) {
        std::cerr << error.what() << '\n';
        return 1;
    }
}
