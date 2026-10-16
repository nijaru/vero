defmodule Comparison.Cell do
  @moduledoc "Private-process mutable cells. Values remain BEAM terms, not native byte arrays."

  def new(value) do
    table = :ets.new(:cell, [:set, :private])
    true = :ets.insert(table, {:value, value})
    table
  end

  def get(cell), do: :ets.lookup_element(cell, :value, 2)
  def put(cell, value), do: :ets.insert(cell, {:value, value})
end

defmodule Comparison.Pool do
  alias Comparison.Cell

  defmodule Lease do
    @enforce_keys [:pool, :ticket, :item]
    defstruct [:pool, :ticket, :item]
  end

  def new(item), do: Cell.new(%{slot: {:free, item}, checkouts: 0, returns: 0})

  def checkout(pool) do
    case Cell.get(pool) do
      %{slot: {:free, item}} = state ->
        ticket = make_ref()
        Cell.put(pool, %{state | slot: {:held, ticket}, checkouts: state.checkouts + 1})
        {:ok, %Lease{pool: pool, ticket: ticket, item: item}}

      _ ->
        {:error, :no_buffer}
    end
  end

  def get(%Lease{pool: pool, ticket: ticket, item: item}) do
    %{slot: {:held, ^ticket}} = Cell.get(pool)
    item
  end

  def release(%Lease{pool: pool, ticket: ticket, item: item}) do
    %{slot: {:held, ^ticket}} = state = Cell.get(pool)
    Cell.put(pool, %{state | slot: {:free, item}, returns: state.returns + 1})
    :ok
  end

  def close(pool) do
    %{slot: {:free, _}} = state = Cell.get(pool)
    Cell.put(pool, %{state | slot: :closed})
  end

  def with_lease(pool, fun) do
    {:ok, lease} = checkout(pool)

    try do
      fun.(lease)
    after
      release(lease)
    end
  end

  def reusable?(pool) do
    case checkout(pool) do
      {:ok, lease} ->
        release(lease)
        true

      {:error, :no_buffer} ->
        false
    end
  end
end

defmodule Comparison.Store do
  alias Comparison.Cell

  def new(limit), do: Cell.new(%{limit: limit, count: 0, reversed: []})

  # The error contains the supplied term itself, including any live ticket/cell.
  def insert(store, item) do
    state = Cell.get(store)

    if state.count >= state.limit do
      {:error, {:policy, item}}
    else
      Cell.put(store, %{state | count: state.count + 1, reversed: [item | state.reversed]})
      :ok
    end
  end

  def items(store), do: Cell.get(store).reversed |> Enum.reverse()
end
