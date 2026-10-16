defmodule Comparison.Output do
  alias Comparison.Cell

  def memory(capacity, allowance \\ -1, failures \\ 0) do
    {:memory,
     Cell.new(%{
       bytes: <<>>,
       capacity: capacity,
       allowance: allowance,
       failures: failures,
       flushes: 0
     })}
  end

  def prefix_error(sink, earlier_success \\ false) do
    {:prefix, Cell.new(%{sink: sink, phase: if(earlier_success, do: :short, else: :error)})}
  end

  def buffered(sink), do: {:buffer, Cell.new(%{sink: sink, pending: <<>>, live: true})}

  def write_some(_writer, <<>>), do: {0, :ok}

  def write_some({:memory, cell}, input) do
    state = Cell.get(cell)

    if state.allowance == 0 do
      Cell.put(cell, %{state | allowance: -1})
      {0, {:error, :refused}}
    else
      n = min(byte_size(input), state.capacity - byte_size(state.bytes))
      n = if state.allowance > 0, do: min(n, state.allowance), else: n

      if n == 0 do
        {0, {:error, :no_space}}
      else
        allowance = if state.allowance > 0, do: state.allowance - n, else: state.allowance

        Cell.put(cell, %{
          state
          | bytes: state.bytes <> binary_part(input, 0, n),
            allowance: allowance
        })

        {n, :ok}
      end
    end
  end

  def write_some({:prefix, cell}, input) do
    state = Cell.get(cell)

    case state.phase do
      :short ->
        Cell.put(cell, %{state | phase: :error})
        write_some(state.sink, binary_part(input, 0, 1))

      :error ->
        Cell.put(cell, %{state | phase: :pass})
        {n, result} = write_some(state.sink, binary_part(input, 0, 1))
        {n, if(result == :ok, do: {:error, :refused}, else: result)}

      :pass ->
        write_some(state.sink, input)
    end
  end

  def write_some({:buffer, cell} = writer, input) do
    %{live: true} = state = Cell.get(cell)

    result = if byte_size(state.pending) == 2, do: drain(writer), else: {0, :ok}

    case result do
      {_, :ok} ->
        state = Cell.get(cell)
        n = min(byte_size(input), 2 - byte_size(state.pending))
        Cell.put(cell, %{state | pending: state.pending <> binary_part(input, 0, n)})
        {n, :ok}

      {_, {:error, reason}} ->
        # Old-buffer progress is never acceptance of this NEW input.
        {0, {:error, reason}}
    end
  end

  # The progress loop accepts a write function; tagged resource writers adapt
  # through the same public boundary. Flush is a separate completion operation.
  def write_all(write, input) when is_function(write, 1), do: write_loop(write, input, 0)
  def write_all(writer, input), do: write_all(&write_some(writer, &1), input)
  defp write_loop(_write, <<>>, done), do: {done, :ok}

  defp write_loop(write, input, done) do
    {n, result} = write.(input)
    true = n >= 0 and n <= byte_size(input)

    case {n, result} do
      {_, {:error, _}} -> {done + n, result}
      {0, :ok} -> {done, {:error, :no_progress}}
      {_, :ok} -> write_loop(write, binary_part(input, n, byte_size(input) - n), done + n)
    end
  end

  def drain({:buffer, cell}) do
    %{live: true} = state = Cell.get(cell)
    {n, result} = write_all(state.sink, state.pending)

    Cell.put(cell, %{state | pending: binary_part(state.pending, n, byte_size(state.pending) - n)})

    case result do
      :ok -> {n, :ok}
      {:error, reason} -> {n, {:error, {:drain, n, reason}}}
    end
  end

  def flush({:memory, cell}) do
    state = Cell.get(cell)
    failed = state.failures > 0
    Cell.put(cell, %{state | flushes: state.flushes + 1, failures: max(0, state.failures - 1)})
    if failed, do: {:error, :downstream}, else: :ok
  end

  def flush({:prefix, cell}), do: flush(Cell.get(cell).sink)

  def flush({:buffer, cell} = writer) do
    case drain(writer) do
      {_, :ok} -> flush(Cell.get(cell).sink)
      {_, error} -> error
    end
  end

  def finish({:buffer, cell} = writer) do
    case flush(writer) do
      :ok ->
        state = Cell.get(cell)
        Cell.put(cell, %{state | live: false, sink: nil})
        {:ok, state.sink}

      {:error, reason} ->
        {:error, {:finish, writer, reason}}
    end
  end

  def with_buffer(writer, body, dispose) do
    case body.(writer) do
      {:ok, value} ->
        case finish(writer) do
          {:ok, sink} ->
            {:ok, {value, sink}}

          {:error, _} = error ->
            dispose.(value)
            error
        end

      {:error, reason} ->
        {:buffer, cell} = writer
        Cell.put(cell, %{Cell.get(cell) | live: false, pending: <<>>, sink: nil})
        {:error, {:body, reason}}
    end
  end

  def pending({:buffer, cell}), do: Cell.get(cell).pending
  def output({:memory, cell}), do: Cell.get(cell).bytes
  def flushes({:memory, cell}), do: Cell.get(cell).flushes
end
