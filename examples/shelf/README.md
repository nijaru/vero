# Shelf

Shelf searches a book catalog over TCP. It listens only on `127.0.0.1`
and prints the port the OS assigned it. From this directory, run:

```sh
vero test
vero run -- books.tsv
```

In another terminal, use the printed port in place of `49152`:

```sh
printf 'Butler\n' | nc 127.0.0.1 49152
```

```json
[{"author":"Octavia E. Butler","title":"Parable of the Sower"}]
```

Send one UTF-8 line per connection, at most 256 bytes including LF. Shelf
trims whitespace and looks for a case-sensitive substring in each row. It
returns the first five matches in file order, or `[]` if nothing matches,
then closes the connection. An empty or malformed line gets
`{"error":"invalid query"}`. Stop the server with Ctrl-C.

## Following a request

[The server](src/main.vro) reads the file once and validates it before
listening. Each row needs an author and a title separated by one tab.
`InvalidRow(2)` means the second row needs fixing. Restart after editing
the file.

[The catalog](src/catalog/lib.vro) filters lines before parsing them. The
`books` helper takes ownership of the traversal, not the file. Each `Book`
borrows its two fields just long enough to write them to the JSON stream.
Breaking after the fifth match stops the scan.

The server accepts four connections per batch and starts a task for each
as it arrives. It waits for all four tasks to finish before accepting the
next batch. A slow client can delay the next batch, but each task has a
five-second I/O deadline. [The loopback test](src/server_test.vro) leaves
one request unfinished while three others get their replies.
