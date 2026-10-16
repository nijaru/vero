defmodule Comparison.Source do
  alias Comparison.{Cell, Pool}

  defmodule Frame do
    @enforce_keys [:lease, :length]
    defstruct [:lease, :length]
  end

  def new(input, pool), do: Cell.new(%{input: input, pool: pool, cursor: 0, frames: 0})

  def next(source) do
    state = Cell.get(source)

    if state.cursor == byte_size(state.input) do
      :done
    else
      length = :binary.at(state.input, state.cursor)
      state = %{state | cursor: state.cursor + 1}
      Cell.put(source, state)

      with {:ok, lease} <- Pool.checkout(state.pool) do
        cond do
          length > 4 ->
            Pool.release(lease)
            {:error, :too_long}

          length > byte_size(state.input) - state.cursor ->
            Pool.release(lease)
            {:error, :truncated}

          true ->
            cell = Pool.get(lease)
            old = Cell.get(cell)
            bytes = binary_part(state.input, state.cursor, length)
            # Binary replacement allocates a new term in the same logical cell.
            Cell.put(cell, bytes <> binary_part(old, length, 4 - length))
            Cell.put(source, %{state | cursor: state.cursor + length, frames: state.frames + 1})
            {:ok, %Frame{lease: lease, length: length}}
        end
      end
    end
  end

  def decode(%Frame{lease: lease, length: 2}) do
    cell = Pool.get(lease)
    <<kind, value, _::binary>> = Cell.get(cell)
    {:ok, %{kind: kind, value: value, payload: {cell, 2}}}
  end

  def decode(%Frame{}), do: {:error, :wrong_length}
  def release(%Frame{lease: lease}), do: Pool.release(lease)

  def payload({cell, length}), do: binary_part(Cell.get(cell), 0, length)

  # A higher-order selected-item filter returns the original live frame. Rejected
  # and malformed frames are released before recursion can reuse the cell.
  def next_selected(source, predicate) do
    case next(source) do
      {:ok, frame} ->
        case decode(frame) do
          {:ok, record} ->
            if predicate.(record) do
              {:ok, frame}
            else
              release(frame)
              next_selected(source, predicate)
            end

          {:error, _} = error ->
            release(frame)
            error
        end

      other ->
        other
    end
  end
end
