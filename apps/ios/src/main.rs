#[cfg(target_os = "ios")]
mod view;

#[cfg(target_os = "ios")]
fn main() {
    use std::{path::PathBuf, sync::Arc};
    view::run(|| {
        char_ios::Phone::load(
            PathBuf::from(std::env::var_os("HOME").unwrap())
                .join("Library/Application Support/Char"),
            Arc::new(char_ssh::device::Device),
        )
    });
}

#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("Run make ios to launch Char on an iPhone simulator.");
}
