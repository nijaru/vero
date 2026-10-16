import host
import records
import drivers
import std/os/env

fun run-command(): io int
  val args = get-args().vector
  if args.length < 2 then throw("missing arguments")
  val name = args[0]
  if args.length != (if name == "query" then 3 else 2) then throw("invalid arguments")
  val input = match host/read-raw(args[1],name == "pipeline")
    Error(message) ->
      host/output(message ++ "\n",True)
      return 1
    Ok(bytes) -> bytes
  val (code,text) = if name == "pipeline" then (0,drivers/pipeline(args[1],input) ++ "\n")
    elif name == "records" || name == "query" || name == "recover" then
      records/command(name,input,if name == "query" then args[2] else "")
    else throw("unknown command")
  if code == 2 then
    host/output(text,True)
    code
  elif not(host/output(text,False)) then
    host/output("io error\n",True)
    1
  else code

pub fun main()
  host/setup()
  val code = try(fn(_) { host/output("io error\n",True); 1 },run-command)
  host/exit-with(code)
