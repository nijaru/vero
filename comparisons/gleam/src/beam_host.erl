-module(beam_host).
-export([cell_new/1, cell_get/1, cell_put/2, ticket/0,
         open/1, read/2, close/1, stdin/0, write/1, diagnostic/1,
         arguments/0, halt/1, start/1, copy/1]).

%% Runtime primitives only. Protocols, parsers and application policy are Gleam.
cell_new(Value) ->
    Table = ets:new(cell, [set, private]),
    true = ets:insert(Table, {value, Value}),
    Table.

cell_get(Table) -> ets:lookup_element(Table, value, 2).
cell_put(Table, Value) ->
    true = ets:insert(Table, {value, Value}),
    nil.
ticket() -> make_ref().
copy(Bytes) -> binary:copy(Bytes).

open(Path) ->
    case file:open(unicode:characters_to_list(Path), [read, raw, binary]) of
        {ok, File} -> {ok, File};
        {error, _} -> {error, nil}
    end.

read(File, Count) ->
    case file:read(File, Count) of
        {ok, Bytes} -> {ok, {some, Bytes}};
        eof -> {ok, none};
        {error, _} -> {error, nil}
    end.

close(File) -> file:close(File), nil.
stdin() -> standard_io.

write(Bytes) ->
    case file:write(standard_io, Bytes) of
        ok -> {ok, nil};
        {error, _} -> {error, nil}
    end.

diagnostic(Bytes) -> file:write(standard_error, Bytes), nil.
arguments() -> [unicode:characters_to_binary(A) || A <- init:get_plain_arguments()].
halt(Status) -> erlang:halt(Status).

start(Main) ->
    %% The CLI owns closed-peer diagnostics, not the stdio server's logger.
    logger:remove_handler(default),
    try Main()
    catch _:_ -> diagnostic(<<"io error\n">>), erlang:halt(1)
    end.
