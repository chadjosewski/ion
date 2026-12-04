use std::io;
use std::process::ExitCode;

use herd_core::launch_policy::Extensions;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if let [command] = args.as_slice() {
        if command == "serve" {
            return herd_daemon::serve_with(Extensions::none());
        }
    }
    let status = herd_daemon::run(&args, &mut io::stdout().lock(), &mut io::stderr().lock());
    std::process::exit(status);
}
