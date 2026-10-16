defmodule Comparison.Drivers do
  alias Comparison.{Cell, Output, Pool, Process, Source, Store}

  def run("borrowed_refusal", _), do: borrowed_refusal()

  def run(name, _)
      when name in [
             "partial_write_retry",
             "error_with_prefix_retry",
             "empty_buffer_retries_flush"
           ] do
    sink =
      Output.memory(
        8,
        if(name == "partial_write_retry", do: 1, else: -1),
        if(name == "empty_buffer_retries_flush", do: 1, else: 0)
      )

    target = if name == "error_with_prefix_retry", do: Output.prefix_error(sink), else: sink
    writer = Output.buffered(target)
    {2, :ok} = Output.write_all(writer, <<10, 20>>)
    {:error, {:finish, held, _}} = Output.finish(writer)
    accepted = byte_size(Output.output(sink))
    pending = Output.pending(held)
    {:ok, _} = Output.finish(held)

    %{
      accepted_before_retry: accepted,
      pending_before_retry: numbers(pending),
      output: numbers(Output.output(sink)),
      flushes: Output.flushes(sink)
    }
  end

  def run("completion_failure_destroys_success", _) do
    guard = Pool.new(Cell.new(<<>>))
    {:ok, success} = Pool.checkout(guard)
    sink = Output.memory(8, -1, 1)

    {:error, {:finish, held, _}} =
      Output.with_buffer(
        Output.buffered(sink),
        fn writer ->
          {1, :ok} = Output.write_all(writer, <<9>>)
          {:ok, success}
        end,
        &Pool.release/1
      )

    %{
      output: numbers(Output.output(sink)),
      destroyed: Cell.get(guard).returns,
      flushes: Output.flushes(sink),
      pending: numbers(Output.pending(held))
    }
  end

  def run(name, input)
      when name in [
             "success",
             "threshold",
             "refused_item",
             "parse_error_returns_buffer",
             "too_long_returns_buffer",
             "truncated_returns_buffer"
           ] do
    backing = Cell.new(<<0, 0, 0, 0>>)
    pool = Pool.new(backing)
    source = Source.new(input, pool)
    rows = Store.new(if(name == "refused_item", do: 1, else: 8))
    stats = Process.stats()
    sink = Output.memory(8)
    result = Process.run(source, rows, sink, stats, if(name == "threshold", do: 20, else: 10))

    case result do
      {:ok, {report, _}} when name in ["success", "threshold"] ->
        Pool.with_lease(pool, fn lease ->
          cell = Pool.get(lease)
          <<first::binary-size(3), _>> = Cell.get(cell)
          Cell.put(cell, first <> <<99>>)
        end)

        reused =
          Pool.with_lease(pool, fn lease -> :binary.at(Cell.get(Pool.get(lease)), 3) == 99 end)

        Pool.close(pool)
        counts = Cell.get(pool)

        %{
          accepted: report.accepted,
          sum: report.sum,
          checksum: report.checksum,
          audit_calls: report.audit_calls,
          frames: Cell.get(source).frames,
          rows: observe_rows(rows),
          output: numbers(Output.output(sink)),
          flushes: Output.flushes(sink),
          reused: reused,
          backing: :binary.at(Cell.get(backing), 3),
          checkouts: counts.checkouts,
          returns: counts.returns
        }

      {:error, {:body, {:policy, refused}}} when name == "refused_item" ->
        state = Cell.get(stats)

        %{
          error: "Policy",
          refused: observe_row(refused),
          rows: observe_rows(rows),
          accepted: state.accepted,
          sum: state.sum,
          audit_calls: state.audit_calls,
          output: numbers(Output.output(sink)),
          pool_reusable: Pool.reusable?(pool)
        }

      {:error, {:body, error}}
      when name in [
             "parse_error_returns_buffer",
             "too_long_returns_buffer",
             "truncated_returns_buffer"
           ] ->
        %{
          error: error_name(error),
          cursor: Cell.get(source).cursor,
          rows: observe_rows(rows),
          output: numbers(Output.output(sink)),
          pool_reusable: Pool.reusable?(pool)
        }
    end
  end

  defp borrowed_refusal do
    backing = Cell.new(<<0, 0, 0, 0>>)
    pool = Pool.new(backing)

    {identity, cell} =
      Pool.with_lease(pool, fn lease ->
        {:error, {:policy, actual}} = Store.insert(Store.new(0), lease)
        cell = Pool.get(actual)
        <<_, rest::binary>> = Cell.get(cell)
        Cell.put(cell, <<7>> <> rest)
        {actual === lease, cell}
      end)

    {reused, value} =
      Pool.with_lease(pool, fn lease ->
        current = Pool.get(lease)
        {current === cell, :binary.at(Cell.get(current), 0)}
      end)

    Pool.close(pool)
    %{refused_identity: identity, reused: reused, value: value}
  end

  defp numbers(binary), do: :binary.bin_to_list(binary)
  defp observe_row(row), do: %{value: row.value, payload: numbers(row.payload)}
  defp observe_rows(store), do: store |> Store.items() |> Enum.map(&observe_row/1)
  defp error_name(:wrong_length), do: "WrongLength"
  defp error_name(:too_long), do: "TooLong"
  defp error_name(:truncated), do: "Truncated"
  defp error_name(:no_buffer), do: "NoBuffer"
end
