from std.sys import argv
from host import (
    read_file,
    read_fd,
    write_fd,
    emit,
    diagnostic,
    ignore_sigpipe,
    exit_status,
)
from records import parse, Index
from drivers import run_pipeline


def query(index: Index, key: String) raises -> Int:
    var entry = index.find(key)
    if not entry:
        return 3
    write_fd(1, entry.value().value)
    emit("\n")
    return 0


def run(args: List[String]) raises -> Int:
    if len(args) < 3:
        diagnostic(
            "usage: records FILE | query FILE KEY | recover FILE | pipeline"
            " CASE\n"
        )
        return 1
    if args[1] == "pipeline":
        emit(run_pipeline(args[2], read_fd(0)) + "\n")
        return 0
    var input = read_file(args[2])
    var index: Index
    try:
        index = parse(input^)
    except error:
        diagnostic(error.message())
        return 2
    if args[1] == "records":
        emit(String(len(index.rows)) + "\n")
        for i in range(len(index.rows)):
            write_fd(1, index.entry(i).key)
            emit("\n")
        return 0
    if args[1] == "query" and len(args) == 4:
        return query(index, args[3])
    if args[1] == "recover":
        var status = query(index, "a")
        if status != 0:
            return status
        var recovered = index^.into_bytes()
        if len(recovered) <= 2:
            raise Error("io error")
        recovered[2] = 110
        var reparsed: Index
        try:
            reparsed = parse(recovered^)
        except error:
            diagnostic(error.message())
            return 2
        return query(reparsed, "a")
    diagnostic("unknown command\n")
    return 1


def main():
    ignore_sigpipe()
    var status = 1
    try:
        var args = List[String]()
        for arg in argv():
            args.append(String(arg))
        status = run(args)
    except error:
        if String(error) == "too large":
            diagnostic("too large\n")
        else:
            diagnostic("io error\n")
    exit_status(status)
