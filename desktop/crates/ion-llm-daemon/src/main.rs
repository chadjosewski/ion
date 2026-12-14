use std::io;
use std::process::ExitCode;

use ion_llm_core::launch_policy::Extensions;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if let [command] = args.as_slice() {
        if command == "serve" {
            return ion_llm_daemon::serve_with(Extensions::none());
        }
    }
    let status = ion_llm_daemon::run(&args, &mut io::stdout().lock(), &mut io::stderr().lock());
    std::process::exit(status);
}
