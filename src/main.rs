use env_logger::Env;
use talkmeter::{
    app::{self, only_copy},
    session,
};

fn main() {
    // `RUST_LOG` still wins when it is set.
    env_logger::Builder::from_env(Env::default().default_filter_or("warn,talkmeter=info")).init();
    // Two copies would both hear the shortcut, and paste and charge twice.
    let Some(mut copy) = only_copy::claim() else {
        log::info!("Talkmeter is already running, so this copy leaves");
        return;
    };
    let session = session::start(session::Options::default());
    let commands = session.commands.clone();
    copy.on_opened_again(move || commands.send(session::Command::ShowStatus));
    app::run(session);
}
