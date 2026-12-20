#[cfg(any(test, all(target_abi = "sim", debug_assertions)))]
mod local;
#[cfg(any(target_os = "ios", test))]
#[cfg_attr(test, allow(dead_code))]
mod view;

#[cfg(target_os = "ios")]
fn main() {
    use std::{path::PathBuf, sync::Arc};
    view::run(|| {
        #[cfg(all(target_abi = "sim", debug_assertions))]
        if let Some(path) = std::env::var_os("CHAR_SIM_DEMO") {
            let dir = PathBuf::from(path);
            return char_ios::Phone::load(dir.join("phone"), Arc::new(local::Local(dir)));
        }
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
