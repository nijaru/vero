actor Main
  new create(env: Env) =>
    Host.setup()
    var status: I32 = 1
    try
      if env.args.size() < 3 then error end
      let command = env.args(1)?
      if env.args.size() != (if command == "query" then 4 else 3 end) then error end
      let arg = env.args(2)?
      let input = if command == "pipeline" then Host.read_bytes(0) else Host.read_file(arg) end
      match input
      | let fault: String => Host.output(2, fault + "\n")
      | let bytes: Array[U8] =>
        if command == "pipeline" then
          let text = Drivers.run(arg, bytes)?
          if Host.output(1, text + "\n") then status = 0 else Host.output(2, "io error\n") end
        elseif (command == "records") or (command == "query") or (command == "recover") then
          let key = if command == "query" then env.args(3)? else "" end
          (let code, let text) = Records.run(command, bytes, key)?
          status = code
          if code == 2 then Host.output(2, text)
          elseif not Host.output(1, text) then status = 1; Host.output(2, "io error\n") end
        else error
        end
      end
    else
      Host.output(2, "io error\n")
    end
    env.exitcode(status)
