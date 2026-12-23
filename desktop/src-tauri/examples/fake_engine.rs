//! Stand-in engine for scripts/check-launch-policy.sh: answers --help, otherwise (on Windows after printing
//! ION_FAKE_ENGINE_LINE) records its pid (and, with
//! ION_FAKE_ENGINE_ARGS, its arguments one per line) and waits, or exits at once with ION_FAKE_ENGINE_EXIT.
fn main() {
    if std::env::args().any(|a| a == "--help") {
        if let Some(path) = std::env::var_os("ION_FAKE_HELP_CALLS") {
            use std::io::Write;
            let mut calls = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            writeln!(calls, "help").unwrap();
        }
        if std::env::var_os("ION_FAKE_HELP_READY")
            .is_some_and(|path| !std::path::Path::new(&path).exists())
        {
            std::process::exit(1);
        }
        println!("-m,    --model FNAME                    model path\n--host HOST                             ip address\n--port PORT                             port\n-t, --threads N                         threads\n-c, --ctx-size N                        context size (env: LLAMA_ARG_CTX_SIZE)\n--log-prefix                            log prefix");
        return;
    }
    // Unix runs this behind a shell wrapper that prints the line; Windows runs a copy of this
    // program as the engine, so it prints the line itself, before the pid file.
    if cfg!(windows) && !std::env::args().any(|a| a == "--version" || a == "--list-devices") {
        if let Some(line) = std::env::var_os("ION_FAKE_ENGINE_LINE") {
            println!("{}", line.to_string_lossy());
        }
    }
    if let Some(path) = std::env::var_os("ION_FAKE_ENGINE_ARGS") {
        let args: Vec<String> = std::env::args().skip(1).collect();
        std::fs::write(path, args.join("\n")).unwrap();
    }
    if let Some(path) = std::env::var_os("ION_FAKE_ENGINE_PID") {
        std::fs::write(path, std::process::id().to_string()).unwrap();
    }
    if let Some(code) = std::env::var_os("ION_FAKE_ENGINE_EXIT") {
        std::process::exit(code.to_string_lossy().parse().unwrap());
    }
    std::thread::sleep(std::time::Duration::from_secs(300));
}
