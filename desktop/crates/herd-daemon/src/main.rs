use std::io;

fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let status = herd_daemon::run(&args, &mut io::stdout().lock(), &mut io::stderr().lock());
    std::process::exit(status);
}
