# A service with two connection slots

Earlier HTTP and task alternatives, not installed APIs. Compare the
[working service](candidate.md#a-service-that-records-a-decision-before-writing).
When does an application need to see how a server limits its resources?

## Start with a handler

```text
import std.http

fn greet(request: http.Request) -> http.Response {
    if request.path == "/health" {
        return http.text(200, "ready\n")
    }
    http.text(404, "not found\n")
}

fn main() throws {
    http.serve("127.0.0.1:8080", greet)?
}
```

A `GET /health` returns status 200 and six body bytes. A `GET /other`
returns 404. Both bodies are static text. The request is borrowed for the
call. The response owns its contents or refers to data that survives the
write. Returning a view of a scratch request buffer as a response body
must fail unless the API explicitly keeps that backing alive. No implicit
copy of a request body is needed for this handler.

The library owns framing, transport and connection cleanup. Returning a
response chooses what to send. It does **not** mean a client received it.
Even this small interface needs documented defaults for concurrency,
request size, deadlines and shutdown. The values below are an explicit
policy for the next program, not proposed universal defaults.

## Change the operating conditions

Run for up to 30 seconds with two slots. A client can connect and send
nothing. A connection gets five seconds from acceptance to finish one
request and response, including reading headers and writing the body.
Use HTTP/1.1 with no keep-alive, pipelining or upgrades. Limit the request
head to 8 KiB and reject bodies. A malformed or stalled client must not
terminate service for everyone else.

The hard limit is **two accepted, server-owned connections**, including any
waiting to start or still being closed. It excludes the listener, the OS
backlog and peer-side sockets. A third client's `connect` can succeed while
both slots are occupied. Do not promise that the third client immediately
gets a refusal or a 503. Sending it a 503 would itself require a connection.

The 30-second deadline requests shutdown. Stop admission, cancel pending
operations and drain admitted work before returning. The deadline is not a
promise to return at exactly 30 seconds. Cleanup can take longer.

## A. Put the policy on the server

Move `greet` unchanged into a `routes` module and export it. Replace `main`:

```text
import routes.greet
import std.http
import std.time

fn main() throws {
    let end = time.now() + 30.seconds
    http.serve("127.0.0.1:8080", greet,
        connections: 2,
        requests_per_connection: 1,
        max_head_bytes: 8192,
        max_body_bytes: 0,
        connection_timeout: 5.seconds,
        until: end,
    )?
}
```

This interface earns its simplicity only if `connections` covers the
whole ownership interval. A pool of two handlers with a queue of accepted
sockets does not meet the contract. The server must reserve capacity before
accepting, or establish an equivalent bound. When full it waits without
accepting more sockets. Shutdown must interrupt that wait too.

A per-connection failure closes that connection. Listener failure or
inability to start a worker stops admission and reaches the caller after
drain. Reaching `end` is a normal stop. A server that deliberately sheds
load and continues on worker refusal would need a different stated policy.

**Test the abstraction:** start a second listener for internal clients.
Both listeners must share the same two slots. Setting `connections: 2` on
each allows four. Setting it to one on each strands capacity when only one
listener has traffic. Before exposing tasks, try a library-level group:

```text
http.serve([public_address, internal_address], greet, connections: 2, ...)
```

The group must wait for readiness across listeners. Two idle accept loops
must not each hoard a slot while another listener has work. A shared
semaphore alone doesn't solve that problem.
