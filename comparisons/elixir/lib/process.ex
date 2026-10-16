defmodule Comparison.Process do
  alias Comparison.{Cell, Output, Source, Store}

  def account(stats, phase, value) do
    state = Cell.get(stats)
    state = %{state | audit_calls: state.audit_calls + 1}

    state =
      if phase == :accepted do
        %{state | accepted: state.accepted + 1, sum: state.sum + value}
      else
        state
      end

    Cell.put(stats, state)
  end

  def stats, do: Cell.new(%{accepted: 0, sum: 0, audit_calls: 0})

  def run(source, store, sink, stats, minimum) do
    predicate = &(&1.kind == 1 and &1.value >= minimum)
    account = &account/3

    Output.with_buffer(
      Output.buffered(sink),
      fn writer -> process(source, store, writer, stats, predicate, account, 0) end,
      fn _report -> :ok end
    )
  end

  defp process(source, store, writer, stats, predicate, account, checksum) do
    case Source.next_selected(source, predicate) do
      :done ->
        {:ok, Map.put(Cell.get(stats), :checksum, checksum)}

      {:ok, frame} ->
        case process_item(frame, store, writer, stats, account) do
          {:ok, sum} -> process(source, store, writer, stats, predicate, account, checksum + sum)
          {:error, _} = error -> error
        end

      {:error, _} = error ->
        error
    end
  end

  defp process_item(frame, store, writer, stats, account) do
    try do
      with {:ok, record} <- Source.decode(frame) do
        account.(stats, :before, record.value)
        # The selected row's payload copy is explicit. Retained rows never refer
        # to the reusable source cell.
        row = %{value: record.value, payload: :binary.copy(Source.payload(record.payload))}

        with :ok <- Store.insert(store, row),
             {_, :ok} <- Output.write_all(writer, <<record.value>>) do
          account.(stats, :accepted, record.value)
          {:ok, Source.payload(record.payload) |> :binary.bin_to_list() |> Enum.sum()}
        else
          {_, {:error, reason}} -> {:error, reason}
          {:error, _} = error -> error
        end
      end
    after
      Source.release(frame)
    end
  end
end
