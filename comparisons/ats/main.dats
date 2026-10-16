#include "share/atspre_staload.hats"
staload "host.sats"
staload "app.sats"
implement main0 (argc, argv) = let
  val () = host_init()
in
  if argc >= 3 then
    if argv[1] = "pipeline" then pipeline_main(argv[2])
    else if argc >= 4 then records_main(argv[1], argv[2], argv[3])
    else records_main(argv[1], argv[2], "")
  else host_done(1)
end
