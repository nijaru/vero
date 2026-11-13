#include <cassert>
#include <concepts>
#include <cstdint>
#include <memory>
#include <string>
#include <type_traits>
#include <utility>

using Score = std::uint64_t;

struct Owned {
    std::string label;
    int *released;
    Owned(std::string text, int &count) : label(std::move(text)), released(&count) {}
    ~Owned() {
        assert(label == "minimum");
        ++*released;
    }
};

struct Entry {
    Score score;
    std::unique_ptr<Owned> owned;
};

Score rank(Score value) { return value; }
Score rank(const Entry &value) { return value.score; }

struct Maker {
    int *calls;
    template <class T> auto operator()(T minimum) const {
        ++*calls;
        return [min = std::move(minimum)](const T &row) { return rank(row) >= rank(min); };
    }
};

struct OtherMaker {
    template <class T> auto operator()(T minimum) const {
        return [min = std::move(minimum)](const T &row) { return rank(row) >= rank(min); };
    }
};

template <class C, class T> using Selection = std::invoke_result_t<const C &, T>;

template <class C, class T> struct Saved {
    Selection<C, T> selected;
};

template <class C, class T> Saved<C, T> save(const C &make, T minimum) {
    return {make(std::move(minimum))};
}

template <class C, class T>
    requires std::copy_constructible<Selection<C, T>>
bool copy_result(const C &make, T minimum, const T &value) {
    auto selected = make(std::move(minimum));
    auto again = selected;
    return selected(value) == again(value);
}

template <class C, class D, class T>
    requires std::same_as<Selection<C, T>, Selection<D, T>>
auto pick(const C &first, const D &second, T left, T right, bool choose_first) -> Selection<C, T> {
    if (choose_first)
        return first(std::move(left));
    return second(std::move(right));
}

static_assert(std::copy_constructible<Selection<Maker, Score>>);
static_assert(!std::copy_constructible<Selection<Maker, Entry>>);
static_assert(
    std::same_as<decltype(std::declval<Saved<Maker, Entry>>().selected), Selection<Maker, Entry>>);
static_assert(!std::same_as<Selection<Maker, Score>, Selection<OtherMaker, Score>>);

int main() {
    int calls = 0;
    int released = 0;
    const Maker make{&calls};
    // Naming/instantiating the result and Saved types made no runtime call.
    assert(calls == 0 && released == 0);
    assert(copy_result(make, Score{20}, Score{30}));
    assert(calls == 1);
    auto chosen = pick(make, make, Score{4}, Score{8}, false);
    assert(!chosen(5) && chosen(9) && calls == 2);

    // The callback owns this exact noncopyable payload through helper + storage.
    {
        Entry minimum{20, std::make_unique<Owned>("minimum", released)};
        auto saved = save(make, std::move(minimum));
        assert(!minimum.owned && calls == 3 && released == 0);
        const Entry low{19, nullptr};
        const Entry high{30, nullptr};
        assert(!saved.selected(low) && saved.selected(high));
        assert(released == 0);
    }
    assert(released == 1 && calls == 3);
}
