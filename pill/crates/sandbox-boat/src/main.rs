//! `pill-sandbox-boat`: boat.dev as a pill sandbox provider.

fn main() {
    let env = pill_sandbox_boat::Env::from_process();
    // A panic is still an answer in JSON, and never shows the key.
    pill_sandbox_sdk::json_panics("pill-sandbox-boat", env.token.iter().cloned().collect());
    let args = pill_sandbox_sdk::args::from_process();
    let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pill_sandbox_boat::main_with(&args, &env))).unwrap_or(1);
    std::process::exit(code);
}
