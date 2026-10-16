platform ""
	requires {
		run! : {} => I32
	}
	exposes [Host]
	packages {}
	provides { "comparison_main": entry! }
	hosted {
		"comparison_arg_byte": Host.arg_byte!,
		"comparison_arg_len": Host.arg_len!,
		"comparison_close": Host.close!,
		"comparison_duplicate": Host.duplicate!,
		"comparison_open": Host.open!,
		"comparison_read": Host.read!,
		"comparison_write": Host.write!,
	}
	targets: {
		inputs_dir: "targets/",
		arm64mac: { inputs: ["libhost.a", app] },
		x64mac: { inputs: ["libhost.a", app] },
	}

import Host

entry! : {} => I32
entry! = |_| run!({})
