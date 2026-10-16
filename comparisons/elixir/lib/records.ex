defmodule Comparison.Records do
  @limit 1_048_576

  def read(path) do
    with {:ok, file} <- :file.open(String.to_charlist(path), [:read, :raw, :binary]) do
      try do
        read_more(file, @limit + 1, [])
      after
        :file.close(file)
      end
    end
  end

  defp read_more(_file, 0, _chunks), do: {:error, :too_large}

  defp read_more(file, remaining, chunks) do
    case :file.read(file, remaining) do
      {:ok, bytes} -> read_more(file, remaining - byte_size(bytes), [bytes | chunks])
      :eof -> {:ok, chunks |> Enum.reverse() |> IO.iodata_to_binary()}
      {:error, _} = error -> error
    end
  end

  def parse(input), do: scan(input, input, 0, 0, nil, [])

  defp scan(<<>>, input, offset, start, _equals, rows) do
    if start == offset,
      do: {:ok, %{input: input, rows: Enum.reverse(rows)}},
      else: {:error, {"missing newline", offset}}
  end

  defp scan(<<byte, rest::binary>>, input, offset, start, equals, rows) do
    cond do
      byte == 10 and equals == nil ->
        {:error, {"missing equals", start}}

      byte == 10 ->
        scan(rest, input, offset + 1, offset + 1, nil, [{start, equals, offset} | rows])

      equals == nil and byte == 61 and offset > start ->
        scan(rest, input, offset + 1, start, offset, rows)

      equals == nil and not key_byte?(byte) ->
        {:error, {"invalid byte", offset}}

      equals != nil and (byte < 32 or byte > 126) ->
        {:error, {"invalid byte", offset}}

      true ->
        scan(rest, input, offset + 1, start, equals, rows)
    end
  end

  defp key_byte?(b), do: b in ?a..?z or b in ?A..?Z or b in ?0..?9 or b == ?_

  def keys(index) do
    Enum.map(index.rows, fn {start, equals, _} ->
      binary_part(index.input, start, equals - start)
    end)
  end

  def find(index, key) do
    Enum.find_value(index.rows, :missing, fn {start, equals, last} ->
      if binary_part(index.input, start, equals - start) == key,
        do: {:ok, binary_part(index.input, equals + 1, last - equals - 1)}
    end)
  end

  # Recovery returns the retained immutable owner. BEAM does not consume the
  # index or invalidate escaped sub-binaries; replacing a byte allocates.
  def recover(index), do: index.input
end
