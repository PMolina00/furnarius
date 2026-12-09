mod arch;
mod auth;
mod cli;
mod control;
mod db;
mod docker;
mod error;
mod server;
mod servers;
mod startup;
mod templates;
mod ws;

use std::process::ExitCode;
use tracing::error;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "furnarius=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error::AppError::Usage(message)) => {
            eprintln!("furnarius: {message}\nRun `furnarius --help` for usage.");
            ExitCode::from(2)
        }
        Err(err) => {
            // The only place a fatal error is logged, so a failed start produces exactly one ERROR line.
            error!(error = %err, "Furnarius stopped because of an error");
            ExitCode::FAILURE
        }
    }
}
