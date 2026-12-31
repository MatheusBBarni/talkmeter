use std::process::ExitCode;

use talkmeter::{app, session};

fn main() -> ExitCode {
    env_logger::init();
    let session = match session::start(session::Options::default()) {
        Ok(session) => session,
        Err(error) => {
            eprintln!("{}", app::strings::start_error(&error));
            if matches!(error, session::StartError::AccessibilityNotGranted) {
                session::request_accessibility();
            }
            return ExitCode::FAILURE;
        }
    };
    app::run(session);
    ExitCode::SUCCESS
}
