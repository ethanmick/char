//! Local profile credentials. Nothing in this module is exposed over the Char wire protocol.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use reqwest::{Url, blocking::Client};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    time::{SystemTime, UNIX_EPOCH},
};

const ISSUER: &str = "https://auth.openai.com";
const DYNAMIC: &str = "dynamic_agent_client";
const PLAN: &str = "chatgpt.tokens.use.direct";
const RESOURCE: &str = "https://api.openai.com/v1";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const LOGIN: &str = "ChatGPT didn’t connect. Sign in again and allow Char to use your plan.";
fn auth(e: impl ToString) -> Failure {
    Failure::new("freehand.chatgpt.sign_in", LOGIN, e)
}
fn transport(e: reqwest::Error) -> Failure {
    Failure::new(
        "freehand.chatgpt.request",
        "Couldn’t reach ChatGPT. Check your connection and try again.",
        e.without_url(),
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn client() -> Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(transport)
}

#[derive(Serialize, Deserialize, Default)]
struct Credentials {
    // Only an explicit login or logout supersedes an in-flight sign-in.
    // Ordinary token rotation does not change the account.
    #[serde(default)]
    session_revision: u64,
    client_id: String,
    subject: String,
    email: String,
    access: String,
    refresh: String,
    expiry: u64,
    scopes: String,
    api_key: String,
    // Keep issued registrations for later sign-ins, without inactive tokens.
    #[serde(default)]
    registrations: std::collections::BTreeMap<String, Registration>,
}
#[derive(Serialize, Deserialize)]
struct Registration {
    subject: String,
    email: String,
}

pub struct Account {
    pub email: Option<String>,
    pub has_key: bool,
    pub choices: Vec<(String, String)>,
}

impl Credentials {
    fn select(&self, choice: Option<&str>) -> Result<String> {
        match choice {
            None => Ok(self.client_id.clone()),
            Some("new") => Ok(String::new()),
            Some(id) if self.registrations.contains_key(id) => Ok(id.to_owned()),
            _ => Err(Failure::new(
                "freehand.chatgpt.registration",
                "Char couldn’t find that account. Run `char freehand accounts` to list saved IDs or `char freehand login new` to add one.",
                "Select ChatGPT registration: unknown client_id",
            )),
        }
    }
    fn activate(
        &mut self,
        id: String,
        claims: &Value,
        token: &Value,
        catalog: &Value,
    ) -> Result<()> {
        let subject = field(claims, "sub")?;
        if self
            .registrations
            .get(&id)
            .is_some_and(|r| r.subject != subject)
        {
            return Err(auth(
                "the returned identity differs from the selected registration",
            ));
        }
        if !catalog["models"]
            .as_array()
            .is_some_and(|models| models.iter().any(|m| m["slug"] == MODEL))
        {
            return Err(Failure::new(
                "freehand.chatgpt.models",
                "This account doesn’t list Astra 6.3. Check your plan access or choose another account.",
                "GET /v1/models omitted gpt-6.3-astra",
            ));
        }
        self.scopes.clear();
        apply(self, token)?;
        self.session_revision = self.session_revision.wrapping_add(1);
        self.client_id = id.clone();
        self.subject = subject.into();
        self.email = claims["email"].as_str().unwrap_or("ChatGPT").into();
        self.registrations.insert(
            id,
            Registration {
                subject: self.subject.clone(),
                email: self.email.clone(),
            },
        );
        Ok(())
    }
}
#[cfg(all(target_os = "macos", not(test)))]
fn vault(home: &Path, data: Option<&[u8]>) -> Result<Vec<u8>> {
    use security_framework::passwords::*;
    let account = home.canonicalize().map_err(io)?.display().to_string();
    let service = "Char Freehand";
    let result = match data {
        Some(bytes) => set_generic_password(service, &account, bytes).map(|_| Vec::new()),
        None => get_generic_password(service, &account),
    };
    match result {
        Err(e) if data.is_none() && e.code() == -25300 => Ok(Vec::new()),
        other => other.map_err(|e| {
            Failure::new(
                "freehand.keychain",
                "Allow Char to access the login keychain, then try again.",
                e,
            )
        }),
    }
}
#[cfg(any(not(target_os = "macos"), test))]
fn vault(home: &Path, data: Option<&[u8]>) -> Result<Vec<u8>> {
    let path = home.join("credentials.json");
    if let Some(data) = data {
        atomic(&path, data)?;
        return Ok(Vec::new());
    }
    read(&path)
}
pub(super) fn lock(home: &Path) -> Result<File> {
    private_dir(home)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("auth.lock"))
        .map_err(io)?;
    file.lock().map_err(io)?;
    Ok(file)
}
fn load(home: &Path) -> Result<Credentials> {
    let bytes = vault(home, None)?;
    if bytes.is_empty() {
        Ok(Credentials::default())
    } else {
        let mut c: Credentials = serde_json::from_slice(&bytes).map_err(auth)?;
        if !c.client_id.is_empty() {
            c.registrations
                .entry(c.client_id.clone())
                .or_insert_with(|| Registration {
                    subject: c.subject.clone(),
                    email: c.email.clone(),
                });
        }
        Ok(c)
    }
}
fn save(home: &Path, c: &Credentials) -> Result<()> {
    vault(home, Some(&serde_json::to_vec(c).map_err(auth)?))?;
    // Hint only. The runtime checks the protected record on every request.
    atomic(
        &home.join("connected"),
        &[
            u8::from(!c.refresh.is_empty()),
            u8::from(!c.api_key.is_empty()),
        ],
    )
}
pub fn configured(home: &Path, mode: Mode) -> bool {
    fs::read(home.join("connected"))
        .ok()
        .and_then(|b| b.get(usize::from(mode == Mode::Api)).copied())
        == Some(1)
}
pub fn sign_out(home: &Path) -> Result<()> {
    let _lock = lock(home)?;
    let mut c = load(home)?;
    c.session_revision = c.session_revision.wrapping_add(1);
    let token = std::mem::take(&mut c.refresh);
    c.access.clear();
    c.expiry = 0;
    save(home, &c)?;
    drop(_lock);
    if !token.is_empty() {
        let _ = client()?
            .post("https://auth.openai.com/api/accounts/oauth/revoke")
            .form(&[
                ("token", token.as_str()),
                ("client_id", c.client_id.as_str()),
                ("token_type_hint", "refresh_token"),
            ])
            .send();
    }
    Ok(())
}
pub fn set_key(home: &Path, key: &str) -> Result<()> {
    let _lock = lock(home)?;
    let mut c = load(home)?;
    c.api_key = key.trim().into();
    save(home, &c)
}
pub fn account(home: &Path) -> Result<Account> {
    let _lock = lock(home)?;
    let c = load(home)?;
    let choices = c
        .registrations
        .into_iter()
        .map(|(id, r)| {
            let suffix = id
                .chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>();
            (id, format!("{} · {}", r.email, suffix))
        })
        .collect();
    Ok(Account {
        email: (!c.refresh.is_empty()).then_some(c.email),
        has_key: !c.api_key.is_empty(),
        choices,
    })
}
fn exchange(form: &[(&str, &str)]) -> Result<Value> {
    let response = client()?.post(TOKEN).form(form).send().map_err(transport)?;
    if !response.status().is_success() {
        let status = response.status();
        if form[0].1 == "refresh_token" && matches!(status.as_u16(), 400 | 401) {
            return Err(Failure::new(
                "freehand.chatgpt.refresh",
                LOGIN,
                format!("refresh_token exchange returned {status}"),
            ));
        }
        return Err(auth(format!(
            "{} token exchange returned {status}",
            form[0].1
        )));
    }
    response.json().map_err(transport)
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| auth(format!("token response missing {key}")))
}
fn apply(c: &mut Credentials, v: &Value) -> Result<()> {
    if let Some(s) = v["scope"].as_str() {
        c.scopes = s.into()
    }
    if !c.scopes.split_whitespace().any(|s| s == PLAN) {
        return Err(auth("plan usage permission missing"));
    }
    c.access = field(v, "access_token")?.into();
    c.refresh = field(v, "refresh_token")?.into();
    c.expiry = now().saturating_add(
        v["expires_in"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| auth("missing expires_in"))?,
    );
    Ok(())
}
pub(crate) fn credential(
    home: &Path,
    mode: Mode,
    rejected: Option<&str>,
) -> Result<(String, String)> {
    let _lock = lock(home)?;
    let mut c = load(home)?;
    if mode == Mode::Api {
        if c.api_key.is_empty() {
            return Err(Failure::new(
                "freehand.api.key",
                "Add an OpenAI API key in Freehand settings.",
                "API credits selected without a key",
            ));
        }
        return Ok((c.api_key, "api".into()));
    }
    if c.refresh.is_empty() {
        return Err(auth("no ChatGPT session"));
    }
    if c.expiry <= now() + 300 || rejected == Some(&c.access) {
        let v = match exchange(&[
            ("grant_type", "refresh_token"),
            ("client_id", &c.client_id),
            ("refresh_token", &c.refresh),
            ("resource", RESOURCE),
        ]) {
            Err(e) if e.site == "freehand.chatgpt.refresh" => {
                c.refresh.clear();
                c.access.clear();
                c.expiry = 0;
                save(home, &c)?;
                return Err(e);
            }
            other => other?,
        };
        apply(&mut c, &v)?;
        save(home, &c)?;
    }
    Ok((c.access, c.client_id))
}
fn verify(token: &str, id: &str, nonce: &str) -> Result<Value> {
    let client = client()?;
    let discovery: Value = client
        .get(format!("{ISSUER}/.well-known/openid-configuration"))
        .send()
        .and_then(|r| r.error_for_status()?.json())
        .map_err(transport)?;
    if discovery["issuer"] != ISSUER {
        return Err(auth("issuer mismatch"));
    }
    let keys: JwkSet = client
        .get(field(&discovery, "jwks_uri")?)
        .send()
        .and_then(|r| r.error_for_status()?.json())
        .map_err(transport)?;
    let kid = decode_header(token)
        .map_err(auth)?
        .kid
        .ok_or_else(|| auth("missing signing key id"))?;
    let key = DecodingKey::from_jwk(keys.find(&kid).ok_or_else(|| auth("unknown signing key"))?)
        .map_err(auth)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&[id]);
    validation.set_issuer(&[ISSUER]);
    validation.set_required_spec_claims(&["iss", "aud", "sub", "exp"]);
    let claims = decode::<Value>(token, &key, &validation)
        .map_err(auth)?
        .claims;
    if claims["nonce"] != nonce {
        return Err(auth("sign-in nonce mismatch"));
    }
    Ok(claims)
}
pub fn open_url(url: &str) -> Result<()> {
    let failure = |condition: String| {
        Failure::new(
            "freehand.browser.open",
            "Char couldn’t open your browser. Check your default browser and try again.",
            condition,
        )
    };
    let status = std::process::Command::new(if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    })
    .arg(url)
    .status()
    .map_err(|e| failure(format!("Launch default browser: {e}")))?;
    if !status.success() {
        return Err(failure(format!("Launch default browser: {status}")));
    }
    Ok(())
}
fn callback(
    listener: TcpListener,
    state: &str,
    cancel: &AtomicBool,
) -> Result<HashMap<String, String>> {
    listener.set_nonblocking(true).map_err(auth)?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) && !cancel.load(Ordering::Relaxed) {
        let mut socket = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(60));
                continue;
            }
            Err(e) => return Err(auth(e)),
        };
        socket.set_nonblocking(false).map_err(auth)?;
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(auth)?;
        let mut line = String::new();
        if BufReader::new(&socket)
            .take(16384)
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let Some(path) = line
            .strip_prefix("GET ")
            .and_then(|s| s.split_whitespace().next())
            .filter(|p| p.starts_with("/auth/callback?"))
        else {
            continue;
        };
        let url = Url::parse(&format!("http://127.0.0.1{path}")).map_err(auth)?;
        let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
        if params.get("state").map(String::as_str) != Some(state) {
            continue;
        }
        let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Char to check your ChatGPT connection. You can close this tab.");
        return Ok(params);
    }
    Err(auth("browser sign-in expired or cancelled"))
}
pub fn login(home: &Path, cancel: &AtomicBool, choice: Option<&str>) -> Result<String> {
    let (host_id, previous, initial) = {
        let _lock = lock(home)?;
        let path = home.join("host-id");
        let mut host = String::from_utf8(read(&path)?).map_err(auth)?;
        if host.is_empty() {
            host = char_api::client::Uuid::new_v4().urn().to_string();
            atomic(&path, host.as_bytes())?
        }
        let c = load(home)?;
        (host, c.select(choice)?, c.session_revision)
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(auth)?;
    let redirect = format!(
        "http://{}/auth/callback",
        listener.local_addr().map_err(auth)?
    );
    let random = || B64.encode(rand::random::<[u8; 32]>());
    let (state, nonce, verifier) = (random(), random(), random());
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse(&format!("{ISSUER}/api/accounts/authorize")).map_err(auth)?;
    url.query_pairs_mut().extend_pairs([
        (
            "client_id",
            if previous.is_empty() {
                DYNAMIC
            } else {
                &previous
            },
        ),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        (
            "scope",
            "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct",
        ),
        ("resource", RESOURCE),
        ("state", &state),
        ("nonce", &nonce),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("ext_agent_host_id", &host_id),
    ]);
    if previous.is_empty() {
        url.query_pairs_mut().append_pair("agent_name_hint", "Char");
    }
    open_url(url.as_str())?;
    let mut params = callback(listener, &state, cancel)?;
    let code = params
        .remove("code")
        .filter(|s| !s.is_empty())
        .ok_or_else(|| auth("authorization declined or missing code"))?;
    let id = params
        .remove("client_id")
        .unwrap_or_else(|| previous.clone());
    if id.is_empty() || id == DYNAMIC || (!previous.is_empty() && id != previous) {
        return Err(auth("invalid issued client id"));
    }
    let v = exchange(&[
        ("grant_type", "authorization_code"),
        ("client_id", &id),
        ("code", &code),
        ("code_verifier", &verifier),
        ("redirect_uri", &redirect),
        ("resource", RESOURCE),
    ])?;
    let claims = verify(field(&v, "id_token")?, &id, &nonce)?;
    // Check plan permission and model eligibility before replacing any account.
    let mut candidate = Credentials::default();
    apply(&mut candidate, &v)?;
    let catalog: Value = client()?
        .get(format!("{RESOURCE}/models"))
        .bearer_auth(&candidate.access)
        .send()
        .and_then(|r| r.error_for_status()?.json())
        .map_err(transport)?;
    let _lock = lock(home)?;
    let mut c = load(home)?;
    if cancel.load(Ordering::Relaxed) || c.session_revision != initial {
        return Err(auth("cancelled or account changed"));
    }
    c.activate(id, &claims, &v, &catalog)?;
    save(home, &c)?;
    Ok(c.email)
}

#[cfg(test)]
pub(super) fn seed(home: &Path) {
    let c = Credentials {
        access: "test-plan".into(),
        refresh: "fixture".into(),
        expiry: now() + 3600,
        client_id: "registered-client".into(),
        scopes: PLAN.into(),
        api_key: "test-api".into(),
        ..Credentials::default()
    };
    save(home, &c).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registration_switch_requires_eligible_model_and_matching_identity() {
        let mut c = Credentials::default();
        assert_eq!(
            c.select(Some("invalid")).unwrap_err().site,
            "freehand.chatgpt.registration"
        );
        let catalog = json!({"models":[{"slug":MODEL}]});
        let token = json!({"scope":PLAN,"access_token":"first","refresh_token":"rotating","expires_in":3600});
        let a = json!({"sub":"a","email":"a@example.com"});
        let b = json!({"sub":"b","email":"b@example.com"});
        assert!(
            c.activate("one".into(), &a, &token, &json!({"models":[]}))
                .is_err()
        );
        assert!(c.refresh.is_empty());
        c.activate("one".into(), &a, &token, &catalog).unwrap();
        assert_eq!(c.select(None).unwrap(), "one");
        assert_eq!(c.select(Some("new")).unwrap(), "");
        let revision = c.session_revision;
        c.activate("two".into(), &b, &token, &catalog).unwrap();
        assert_ne!(revision, c.session_revision);
        assert!(c.activate("one".into(), &b, &token, &catalog).is_err());
        assert_eq!(c.select(Some("one")).unwrap(), "one");
        c.activate("one".into(), &a, &token, &catalog).unwrap();
        assert_eq!(c.subject, "a");
    }
    #[test]
    fn plan_permission_required_and_rotated_tokens_replace_old() {
        let mut c = Credentials::default();
        let mut token = json!({"access_token":"first","refresh_token":"old","scope":"openid","expires_in":3600});
        assert!(apply(&mut c, &token).is_err());
        token["scope"] = json!("openid chatgpt.tokens.use.direct");
        apply(&mut c, &token).unwrap();
        let revision = c.session_revision;
        let v = json!({"access_token":"second","refresh_token":"new","expires_in":3600});
        apply(&mut c, &v).unwrap();
        assert_eq!(c.session_revision, revision);
        assert_eq!((c.access.as_str(), c.refresh.as_str()), ("second", "new"));
        assert!(c.expiry > now() + 300)
    }
    #[test]
    fn loopback_ignores_unrelated_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let worker =
            thread::spawn(move || callback(listener, "expected", &AtomicBool::new(false)).unwrap());
        for state in ["unrelated", "expected"] {
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            writeln!(
                s,
                "GET /auth/callback?code=example&state={state} HTTP/1.1\r\n\r"
            )
            .unwrap();
            let mut result = String::new();
            let _ = s.read_to_string(&mut result);
        }
        let data = worker.join().unwrap();
        assert_eq!(data["state"], "expected")
    }
}
