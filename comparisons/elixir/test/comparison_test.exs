ExUnit.start()

defmodule ComparisonTest do
  use ExUnit.Case, async: true
  alias Comparison.{Cell, Output, Pool, Source, Store}

  test "refusal preserves ticket identity; reuse changes a live cell view, not old binaries" do
    cell = Cell.new(<<1, 10, 0, 0>>)
    pool = Pool.new(cell)
    {:ok, lease} = Pool.checkout(pool)
    assert Pool.checkout(pool) == {:error, :no_buffer}
    refute Pool.reusable?(pool)
    assert {:error, {:policy, actual}} = Store.insert(Store.new(0), lease)
    assert actual === lease
    assert Pool.get(actual) === cell
    view = {cell, 2}
    old_binary = Source.payload(view)
    Pool.release(actual)
    {:ok, next} = Pool.checkout(pool)
    assert next.ticket !== lease.ticket
    assert Pool.get(next) === cell
    Cell.put(cell, <<1, 20, 0, 0>>)
    assert Source.payload(view) == <<1, 20>>
    assert old_binary == <<1, 10>>
    assert_raise MatchError, fn -> Pool.get(lease) end
    assert_raise MatchError, fn -> Pool.release(lease) end
    Pool.release(next)
    Pool.close(pool)
    assert Cell.get(cell) == <<1, 20, 0, 0>>
    assert Pool.checkout(pool) == {:error, :no_buffer}
  end

  test "write_all accumulates earlier success and same-call error acceptance" do
    sink = Output.memory(8)
    writer = Output.prefix_error(sink, true)
    assert {2, {:error, :refused}} = Output.write_all(writer, <<10, 20, 30>>)
    assert Output.output(sink) == <<10, 20>>
    assert {1, :ok} = Output.write_all(writer, <<30>>)
    assert Output.output(sink) == <<10, 20, 30>>
    assert {0, {:error, :no_progress}} = Output.write_all(fn _ -> {0, :ok} end, <<1>>)
  end

  test "failed drain accepts zero NEW input and retains precisely the old suffix" do
    sink = Output.memory(8, 1)
    writer = Output.buffered(sink)
    assert {2, :ok} = Output.write_all(writer, <<10, 20>>)
    assert {0, {:error, {:drain, 1, :refused}}} = Output.write_some(writer, <<30>>)
    assert Output.pending(writer) == <<20>>
    assert Output.output(sink) == <<10>>
    assert Output.flushes(sink) == 0
    assert {1, :ok} = Output.write_some(writer, <<30>>)
    assert {:ok, ^sink} = Output.finish(writer)
    assert Output.output(sink) == <<10, 20, 30>>
  end

  test "completion failure holds the live buffer and releases the actual success lease" do
    resource = Cell.new(:resource)
    pool = Pool.new(resource)
    {:ok, success} = Pool.checkout(pool)
    sink = Output.memory(8, -1, 1)
    writer = Output.buffered(sink)

    assert {:error, {:finish, held, :downstream}} =
             Output.with_buffer(
               writer,
               fn out ->
                 assert Pool.get(success) === resource
                 assert Pool.checkout(pool) == {:error, :no_buffer}
                 assert {1, :ok} = Output.write_all(out, <<9>>)
                 assert Output.flushes(sink) == 0
                 {:ok, success}
               end,
               &Pool.release/1
             )

    assert held === writer
    assert Output.pending(held) == <<>>
    assert Cell.get(pool).returns == 1
    assert Pool.reusable?(pool)
    assert_raise MatchError, fn -> Pool.get(success) end
    assert {:ok, ^sink} = Output.finish(held)
    assert Output.flushes(sink) == 2
    assert Output.output(sink) == <<9>>
    assert_raise MatchError, fn -> Output.finish(held) end
  end

  test "successful completion transfers the success lease, while body failure never flushes" do
    pool = Pool.new(:resource)
    {:ok, success} = Pool.checkout(pool)
    sink = Output.memory(8)

    assert {:ok, {returned, ^sink}} =
             Output.with_buffer(
               Output.buffered(sink),
               fn _ -> {:ok, success} end,
               &Pool.release/1
             )

    assert returned === success
    assert Pool.get(returned) == :resource
    assert Pool.checkout(pool) == {:error, :no_buffer}
    Pool.release(returned)

    writer = Output.buffered(sink)

    assert {:error, {:body, :stopped}} =
             Output.with_buffer(
               writer,
               fn out ->
                 assert {1, :ok} = Output.write_all(out, <<9>>)
                 {:error, :stopped}
               end,
               fn _ -> flunk("no success exists to dispose") end
             )

    assert Output.pending(writer) == <<>>
    assert Output.output(sink) == <<>>
    assert Output.flushes(sink) == 1
    assert_raise MatchError, fn -> Output.finish(writer) end
  end
end
