//! Binary entry point: parse argv, lock streams, map results.
//! Argument wiring and usage-error rendering live in `cli`.

mod cli;

use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use minigrep::run;

fn main() -> ExitCode {
    let config = match cli::parse_from(std::env::args_os()) {
        Ok(cli::Parsed::Run(config)) => config,
        Ok(cli::Parsed::Help(error)) => {
            // Not a usage error; clap owns help/version output and exit code 0.
            return match error.print() {
                Ok(()) => ExitCode::from(error.exit_code() as u8),
                Err(_) => ExitCode::from(2),
            };
        }
        Err(error) => {
            let stderr = io::stderr();
            let mut stderr_lock = stderr.lock();
            // A stderr failure still exits 2; there is nowhere to report it.
            let _ = cli::render_usage_error(&mut stderr_lock, &error);
            return ExitCode::from(2);
        }
    };

    let stdin = io::stdin();
    let stdin_lock = stdin.lock();
    let stdout = io::stdout();
    let stdout_lock = stdout.lock();
    let mut writer = BufWriter::new(stdout_lock);
    let stderr = io::stderr();
    let mut stderr_lock = stderr.lock();

    match run(&config, stdin_lock, &mut writer, &mut stderr_lock) {
        Ok(report) => ExitCode::from(report.exit_code() as u8),
        Err(error) => {
            let _ = writeln!(stderr_lock, "minigrep: {error}");
            ExitCode::from(2)
        }
    }
}
