defmodule Comparison.CLI do
  alias Comparison.{Drivers, Records}

  def main(args) do
    # The default logger targets stdout. A closed peer can make the stdio
    # server log its own failure; the CLI owns the one normalized diagnostic.
    :logger.remove_handler(:default)

    # Expected I/O errors are data, not exceptions escaping to the VM logger.
    status =
      try do
        dispatch(args)
      rescue
        _ -> fail("io error\n", 1)
      catch
        _, _ -> fail("io error\n", 1)
      end

    System.halt(status)
  end

  defp dispatch(["pipeline", name]) do
    case IO.binread(:stdio, :eof) do
      input when is_binary(input) -> write([:json.encode(Drivers.run(name, input)), "\n"])
      :eof -> write([:json.encode(Drivers.run(name, <<>>)), "\n"])
      _ -> fail("io error\n", 1)
    end
  end

  defp dispatch([command, path | rest]) when command in ["records", "query", "recover"] do
    with {:ok, bytes} <- Records.read(path),
         {:ok, index} <- Records.parse(bytes) do
      case {command, rest} do
        {"records", []} ->
          write([
            Integer.to_string(length(index.rows)),
            "\n",
            Enum.map(Records.keys(index), &[&1, "\n"])
          ])

        {"query", [key]} ->
          case Records.find(index, key) do
            {:ok, value} -> write([value, "\n"])
            :missing -> 3
          end

        {"recover", []} ->
          {:ok, before} = Records.find(index, "a")
          owner = Records.recover(index)
          <<prefix::binary-size(2), _, suffix::binary>> = owner
          {:ok, changed} = Records.parse(prefix <> "n" <> suffix)
          {:ok, after_value} = Records.find(changed, "a")
          write([before, "\n", after_value, "\n"])

        _ ->
          fail("io error\n", 1)
      end
    else
      {:error, {reason, offset}} when is_binary(reason) -> fail("#{reason} at #{offset}\n", 2)
      {:error, :too_large} -> fail("too large\n", 1)
      {:error, _} -> fail("io error\n", 1)
    end
  end

  defp dispatch(_), do: fail("io error\n", 1)

  defp write(data) do
    case :file.write(:standard_io, data) do
      :ok -> 0
      _ -> fail("io error\n", 1)
    end
  end

  defp fail(message, status) do
    :file.write(:standard_error, message)
    status
  end
end
