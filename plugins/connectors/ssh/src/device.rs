//! In-process SSH for clients without an ssh executable. Only this adapter
//! knows how to turn the pairing code and Keychain entry into an RPC stream.
use super::{pairing::Invitation, *};
use base64::{Engine, engine::general_purpose::STANDARD};
use char_client::offline;
use russh::{
    client,
    keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use std::{os::unix::net::UnixStream, sync::Arc, thread, time::Duration};

fn invalid(reason: impl ToString) -> Failure {
    Failure::new(
        "ssh.invitation",
        "Copy the pairing code from the computer where you ran this phone’s command.",
        reason,
    )
}
fn parse(text: &str) -> Result<Invitation> {
    let bytes = STANDARD
        .decode(
            text.trim()
                .strip_prefix("char1-")
                .ok_or_else(|| invalid("missing code prefix"))?,
        )
        .map_err(|_| invalid("invalid pairing code encoding"))?;
    serde_json::from_slice(&bytes).map_err(|_| invalid("invalid pairing record"))
}
pub fn host(code: &str, public: &str) -> Result<Host> {
    let i = parse(code)?;
    if i.device != public || i.runtime.is_nil() || i.port == 0 || i.address.is_empty() {
        return Err(invalid("device or destination mismatch"));
    }
    Ok(Host {
        runtime: i.runtime,
        name: i.address.trim_end_matches(".local").into(),
        connector: "device-ssh".into(),
        destination: code.trim().into(),
        executable: String::new(),
        profile: None,
    })
}
fn key_error(reason: impl ToString) -> Failure {
    Failure::new(
        "ssh.device.key",
        "Char couldn’t access the device key. Unlock your phone and try again.",
        reason,
    )
}
pub struct Device;
#[cfg(target_os = "ios")]
const SERVICE: &str = "local.char.ios.ssh";

#[cfg(target_os = "ios")]
pub fn generate() -> Result<String> {
    let key =
        PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).map_err(key_error)?;
    let public = STANDARD.encode(key.public_key().to_bytes().map_err(key_error)?);
    security_framework::passwords::set_generic_password(
        SERVICE,
        &public,
        &key.to_bytes().map_err(key_error)?,
    )
    .map_err(key_error)?;
    Ok(public)
}
#[cfg(target_os = "ios")]
pub fn forget(code: &str) -> Result<()> {
    let account = parse(code)?.device;
    match security_framework::passwords::delete_generic_password(SERVICE, &account) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == -25300 => Ok(()),
        Err(e) => Err(key_error(e)),
    }
}
#[cfg(target_os = "ios")]
impl Connector for Device {
    fn connect(&self, host: &Host) -> Result<Client> {
        let public = parse(&host.destination)?.device;
        let bytes = security_framework::passwords::get_generic_password(SERVICE, &public)
            .map_err(key_error)?;
        connect(host, PrivateKey::from_bytes(&bytes).map_err(key_error)?)
    }
}
struct Pin(String);
impl client::Handler for Pin {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(key
            .public_key()
            .to_bytes()
            .is_ok_and(|bytes| STANDARD.encode(bytes) == self.0))
    }
}
fn connection(reason: impl ToString) -> Failure {
    Failure::new(
        "ssh.device.connect",
        "Couldn’t connect. Check that the computer is reachable and Char is sharing, then retry.",
        reason,
    )
}
pub fn connect(host: &Host, key: PrivateKey) -> Result<Client> {
    let invite = parse(&host.destination)?;
    if host.connector != "device-ssh"
        || invite.runtime != host.runtime
        || STANDARD.encode(key.public_key().to_bytes().map_err(key_error)?) != invite.device
    {
        return Err(invalid("saved host identity mismatch"));
    }
    let (rpc, pipe) = UnixStream::pair().map_err(offline)?;
    pipe.set_nonblocking(true).map_err(offline)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(offline)?;
    thread::spawn(move || {
        rt.block_on(async move {
            let session = async {
                let config = client::Config {
                    keepalive_interval: Some(Duration::from_secs(5)),
                    keepalive_max: 3,
                    ..Default::default()
                };
                let mut session = client::connect(
                    Arc::new(config),
                    (invite.address.as_str(), invite.port),
                    Pin(invite.server),
                )
                .await
                .map_err(connection)?;
                if !session
                    .authenticate_publickey(
                        invite.user,
                        PrivateKeyWithHashAlg::new(Arc::new(key), None),
                    )
                    .await
                    .map_err(connection)?
                    .success()
                {
                    return Err(connection("device authentication rejected"));
                }
                let channel = session.channel_open_session().await.map_err(connection)?;
                channel
                    .exec(true, "char bridge")
                    .await
                    .map_err(connection)?;
                Ok((session, channel.into_stream()))
            };
            match tokio::time::timeout(Duration::from_secs(12), session)
                .await
                .map_err(connection)
                .and_then(|r| r)
            {
                Ok((_session, mut stream)) => {
                    let _ = tx.send(Ok(()));
                    if let Ok(mut socket) = tokio::net::UnixStream::from_std(pipe) {
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            }
        })
    });
    rx.recv_timeout(Duration::from_secs(14))
        .map_err(connection)??;
    char_rpc::local(rpc, host.runtime)
}

#[cfg(target_os = "ios")]
impl char_client::directory::Pairing for Device {
    fn begin(&self) -> Result<String> {
        generate()
    }
    fn command(&self, request: &str) -> String {
        format!("char pair {request}")
    }
    fn finish(&self, request: &str, response: &str) -> Result<Host> {
        host(response, request)
    }
    fn forget(&self, host: &Host) -> Result<()> {
        forget(&host.destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_a_different_device_or_runtime_before_connecting() {
        let key = PrivateKey::random(&mut rand::rng(), russh::keys::Algorithm::Ed25519).unwrap();
        let public = STANDARD.encode(key.public_key().to_bytes().unwrap());
        let i = Invitation {
            runtime: char_api::client::Uuid::new_v4(),
            address: "test.local".into(),
            port: 22,
            user: "owner".into(),
            server: public.clone(),
            device: public.clone(),
        };
        let code = format!("char1-{}", STANDARD.encode(serde_json::to_vec(&i).unwrap()));
        assert!(host(&code, "wrong").is_err());
        assert!(host("char1-bad", &public).is_err());
        let mut h = host(&code, &public).unwrap();
        assert_eq!(h.name, "test");
        h.runtime = char_api::client::Uuid::new_v4();
        assert_eq!(connect(&h, key).err().unwrap().site, "ssh.invitation");
    }
}
