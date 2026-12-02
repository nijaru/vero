defmodule Batch do
  def decide([], _value), do: {true, []}

  def decide([rule | rest], value) do
    with {true, next} <- step(rule, value),
         {keep, tail} <- decide(rest, value) do
      {keep, [next | tail]}
    else
      {false, failed} -> {false, [failed | rest]}
    end
  end

  defp step({:minimum, n} = rule, value), do: {value >= n, rule}
  defp step({:budget, 0} = rule, _value), do: {false, rule}
  defp step({:budget, left}, _value), do: {true, {:budget, left - 1}}

  def summarize(values, plan, max) do
    values
    |> Enum.with_index(1)
    |> Enum.reduce_while({:ok, {0, 0}, plan}, fn {value, row}, {:ok, {count, sum}, plan} ->
      case decide(plan, value) do
        {false, next} -> {:cont, {:ok, {count, sum}, next}}
        {true, next} when value <= max - sum -> {:cont, {:ok, {count + 1, sum + value}, next}}
        {true, next} -> {:halt, {:sum_overflow, row, {count, sum}, next}}
      end
    end)
  end
end

max = 18_446_744_073_709_551_615
primary = [{:minimum, 1}, {:budget, 2}]
audit = [{:budget, 2}, {:minimum, 2}]
{:ok, {0, 0}, audit} = Batch.summarize([1], audit, max)
{:sum_overflow, 2, {1, ^max}, primary} = Batch.summarize([max, 1, 9], primary, max)
{:ok, {0, 0}, _primary} = Batch.summarize([7], primary, max)
{:ok, {1, 7}, _audit} = Batch.summarize([7], audit, max)
