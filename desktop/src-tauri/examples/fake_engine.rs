//! Stand-in engine for scripts/check-launch-policy.sh: answers --help, otherwise records its pid and waits,
//! or exits at once with HERD_FAKE_ENGINE_EXIT.
fn main() {
    if std::env::args().any(|a| a == "--help") {
        println!("-m,    --model FNAME                    model path\n--host HOST                             ip address\n--port PORT                             port");
        return;
    }
    if let Some(path) = std::env::var_os("HERD_FAKE_ENGINE_PID") { std::fs::write(path, std::process::id().to_string()).unwrap(); }
    if let Some(code) = std::env::var_os("HERD_FAKE_ENGINE_EXIT") { std::process::exit(code.to_string_lossy().parse().unwrap()); }
    std::thread::sleep(std::time::Duration::from_secs(300));
}
