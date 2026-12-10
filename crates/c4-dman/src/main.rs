use clap::Parser;

#[derive(Parser)]
#[command(
    version,
    about = "Control4 database management and Director diagnostics"
)]
struct Cli {
    #[command(flatten)]
    args: c4_dman::Args,
}

fn main() -> std::process::ExitCode {
    match c4_dman::run(Cli::parse().args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dman: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
