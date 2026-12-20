use char_api::{
    Result,
    client::{RuntimeId, Uuid},
};

use char_client::{
    Client,
    directory::{Connector, Host, Pairing},
};
use std::path::PathBuf;
pub struct Local(pub PathBuf);
impl Connector for Local {
    fn connect(&self, host: &Host) -> Result<Client> {
        let socket = std::os::unix::net::UnixStream::connect(self.0.join("rpc/local.sock"))
            .or_else(|_| std::os::unix::net::UnixStream::connect(self.0.join("rpc/char.sock")))
            .map_err(char_client::offline)?;
        char_rpc::local(socket, host.runtime)
    }
}
impl Pairing for Local {
    fn begin(&self) -> Result<String> {
        Ok(Uuid::new_v4().to_string())
    }
    fn command(&self, request: &str) -> String {
        request.into()
    }
    fn finish(&self, _: &str, code: &str) -> Result<Host> {
        Ok(Host {
            runtime: code.parse::<RuntimeId>().map_err(char_client::offline)?,
            name: "Demo".into(),
            connector: "socket".into(),
            destination: String::new(),
            executable: String::new(),
            profile: None,
        })
    }
    fn forget(&self, _: &Host) -> Result<()> {
        Ok(())
    }
}
