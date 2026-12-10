#![forbid(unsafe_code)]
fn main() {
    if c4_drivers::worker_main().is_err() {
        std::process::exit(1);
    }
}
