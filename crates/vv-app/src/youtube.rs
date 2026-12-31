//! YouTube sign-in and upload. The user brings the credentials: YouTube's
//! policies forbid putting them in an open source project.

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Uploads, and the name of the channel they go to: nothing else of the account.
const SCOPES: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly";
/// YouTube wants multiples of 256 KiB.
const CHUNK: u64 = 8 << 20;
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Failures in a row before an upload gives up: about ten minutes offline.
const MAX_FAILURES: u32 = 14;
pub(crate) const MAX_THUMBNAIL_BYTES: u64 = 50 << 20;

#[derive(Clone)]
pub(crate) struct Servers {
    accounts: String,
    token: String,
    revoke: String,
    api: String,
    retry_unit: Duration,
}

impl Default for Servers {
    fn default() -> Self {
        Self {
            accounts: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com".into(),
            retry_unit: Duration::from_secs(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Client {
    pub(crate) id: String,
    pub(crate) secret: String,
}

impl Client {
    /// From the file the Google Cloud console offers to download.
    pub(crate) fn from_json(text: &str) -> Option<Self> {
        let json: Value = serde_json::from_str(text).ok()?;
        let installed = &json["installed"];
        Self::new(
            installed["client_id"].as_str()?,
            installed["client_secret"].as_str()?,
        )
    }

    pub(crate) fn new(id: &str, secret: &str) -> Option<Self> {
        let (id, secret) = (id.trim(), secret.trim());
        (id.ends_with(".apps.googleusercontent.com") && !secret.is_empty()).then(|| Self {
            id: id.to_owned(),
            secret: secret.to_owned(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Account {
    refresh_token: String,
    pub(crate) channel: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Visibility {
    Public,
    Unlisted,
    #[default]
    Private,
    Scheduled,
}

/// The choices of an upload that the next one starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Options {
    pub(crate) description: String,
    pub(crate) tags: String,
    pub(crate) category: u32,
    pub(crate) visibility: Visibility,
    pub(crate) made_for_kids: bool,
    pub(crate) notify_subscribers: bool,
    pub(crate) paid_promotion: bool,
    pub(crate) altered_content: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            description: String::new(),
            tags: String::new(),
            category: 20,
            visibility: Visibility::Private,
            made_for_kids: false,
            notify_subscribers: true,
            paid_promotion: false,
            altered_content: false,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Store {
    pub(crate) client: Option<Client>,
    pub(crate) account: Option<Account>,
    pub(crate) options: Options,
}

impl Store {
    fn path() -> Option<PathBuf> {
        Some(vv_core::dirs::config()?.join("frametane").join("youtube"))
    }

    pub(crate) fn load() -> Self {
        Self::path().map_or_else(Self::default, |path| Self::load_from(&path))
    }

    pub(crate) fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("no configuration folder")?;
        self.save_to(&path).map_err(|e| e.to_string())
    }

    fn load_from(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|sealed| secret::open(&sealed))
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default()
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        let sealed = secret::seal(&serde_json::to_vec(self)?)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("new");
        secret::write(&new, &sealed)?;
        fs::rename(new, path)
    }
}

/// Only this Windows user can open what is sealed.
#[cfg(windows)]
mod secret {
    use std::io;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr().cast_mut(),
        }
    }

    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: filled by a successful call, freed once.
        unsafe {
            let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData.cast());
            data
        }
    }

    pub(super) fn seal(data: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = blob(&[]);
        // SAFETY: `data` outlives the call, which only reads it.
        let done = unsafe {
            CryptProtectData(
                &blob(data),
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(take(out))
    }

    pub(super) fn open(data: &[u8]) -> Option<Vec<u8>> {
        let mut out = blob(&[]);
        // SAFETY: as in `seal`.
        let done = unsafe {
            CryptUnprotectData(
                &blob(data),
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        (done != 0).then(|| take(out))
    }

    pub(super) fn write(path: &Path, data: &[u8]) -> io::Result<()> {
        std::fs::write(path, data)
    }
}

#[cfg(not(windows))]
mod secret {
    use std::io::{self, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;

    pub(super) fn seal(data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(data.to_vec())
    }

    pub(super) fn open(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }

    pub(super) fn write(path: &Path, data: &[u8]) -> io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        options.open(path)?.write_all(data)
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // The tests serve from this computer.
        .https_only(!cfg!(test))
        .user_agent("Frametane")
        // The body of an error says what went wrong.
        .http_status_as_error(false)
        // To YouTube a 308 is "send the rest", not a redirect.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_per_write(Some(Duration::from_secs(60)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

struct Answer {
    status: u16,
    location: Option<String>,
    /// Bytes YouTube has, from the `Range` header.
    received: Option<u64>,
    body: String,
}

impl Answer {
    fn read(
        response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<Self, String> {
        let mut response = response.map_err(|e| e.to_string())?;
        let header = |name: &str| {
            let value = response.headers().get(name)?.to_str().ok()?;
            Some(value.to_owned())
        };
        let location = header("location");
        let received = header("range")
            .and_then(|range| range.rsplit('-').next()?.trim().parse::<u64>().ok())
            .map(|last| last + 1);
        Ok(Self {
            status: response.status().as_u16(),
            location,
            received,
            body: response.body_mut().read_to_string().unwrap_or_default(),
        })
    }

    fn json(self) -> Result<Value, String> {
        if !(200..300).contains(&self.status) {
            return Err(self.error());
        }
        serde_json::from_str(&self.body).map_err(|e| e.to_string())
    }

    fn error(&self) -> String {
        let json: Value = serde_json::from_str(&self.body).unwrap_or_default();
        [
            &json["error"]["message"],
            &json["error_description"],
            &json["error"],
        ]
        .into_iter()
        .find_map(Value::as_str)
        .map_or_else(|| format!("HTTP {}", self.status), str::to_owned)
    }
}

fn base64_url(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for chunk in data.chunks(3) {
        let bits = chunk
            .iter()
            .chain([&0, &0])
            .take(3)
            .fold(0u32, |bits, &byte| bits << 8 | u32::from(byte));
        for digit in 0..=chunk.len() {
            text.push(DIGITS[(bits >> (18 - 6 * digit) & 63) as usize] as char);
        }
    }
    text
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn unpercent(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let code = (byte == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        bytes.push(code.unwrap_or(if byte == b'+' { b' ' } else { byte }));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(base64_url(&bytes))
}

/// A sign-in the browser finishes: Google sends it back to `listener`.
pub(crate) struct SignIn {
    pub(crate) url: String,
    client: Client,
    servers: Servers,
    listener: TcpListener,
    redirect: String,
    verifier: String,
    state: String,
}

impl SignIn {
    pub(crate) fn new(client: Client, servers: Servers) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}");
        let (verifier, state) = (random()?, random()?);
        let query = [
            ("client_id", client.id.as_str()),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("code_challenge", &base64_url(&Sha256::digest(&verifier))),
            ("code_challenge_method", "S256"),
            ("state", &state),
            // Without it a second sign-in gives no refresh token.
            ("prompt", "consent select_account"),
            ("access_type", "offline"),
        ]
        .map(|(key, value)| format!("{key}={}", percent(value)))
        .join("&");
        Ok(Self {
            url: format!("{}?{query}", servers.accounts),
            client,
            servers,
            listener,
            redirect,
            verifier,
            state,
        })
    }

    /// Blocks until the browser comes back or `cancel` is set.
    pub(crate) fn finish(self, cancel: &AtomicBool) -> Result<Account, String> {
        let code = self.wait_for_code(cancel)?;
        let token = agent().post(&self.servers.token).send_form([
            ("client_id", self.client.id.as_str()),
            ("client_secret", &self.client.secret),
            ("code", &code),
            ("code_verifier", &self.verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", &self.redirect),
        ]);
        let token = Answer::read(token)?.json()?;
        let granted = token["scope"].as_str().unwrap_or(SCOPES);
        if !SCOPES.split(' ').all(|scope| granted.contains(scope)) {
            return Err(t!("youtube.not_allowed").into_owned());
        }
        let text = |key: &str| token[key].as_str().map(str::to_owned);
        let (Some(access), Some(refresh_token)) = (text("access_token"), text("refresh_token"))
        else {
            return Err(t!("youtube.not_allowed").into_owned());
        };
        let url = format!(
            "{}/youtube/v3/channels?part=snippet&mine=true",
            self.servers.api
        );
        let channels = agent()
            .get(url)
            .header("Authorization", format!("Bearer {access}"))
            .call();
        let channels = Answer::read(channels)?.json()?;
        let channel = channels["items"][0]["snippet"]["title"]
            .as_str()
            .ok_or_else(|| t!("youtube.no_channel").into_owned())?
            .to_owned();
        Ok(Account {
            refresh_token,
            channel,
        })
    }

    fn wait_for_code(&self, cancel: &AtomicBool) -> Result<String, String> {
        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) || start.elapsed() > SIGN_IN_TIMEOUT {
                return Err(t!("youtube.sign_in_stopped").into_owned());
            }
            let Ok((mut stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut line = String::new();
            // Browsers also open connections they send nothing on.
            if BufReader::new((&stream).take(16 << 10))
                .read_line(&mut line)
                .is_err()
            {
                continue;
            }
            let answer = self.read_redirect(&line);
            let page = match &answer {
                Some(Ok(_)) => t!("youtube.page_done"),
                Some(Err(_)) => t!("youtube.page_failed"),
                None => "".into(),
            };
            let page = format!(
                "<!doctype html><meta charset=utf-8><title>Frametane</title><body style=\"font:18px system-ui;margin:20vh auto;max-width:30em;text-align:center\">{page}"
            );
            let status = if answer.is_some() {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            if let Some(answer) = answer {
                return answer;
            }
        }
    }

    /// `None` for a request that is not Google's answer to this sign-in.
    fn read_redirect(&self, line: &str) -> Option<Result<String, String>> {
        let target = line.strip_prefix("GET /?")?.split(' ').next()?;
        let value = |name: &str| {
            target
                .split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
                .map(unpercent)
        };
        if value("state")? != self.state {
            return None;
        }
        match (value("code"), value("error")) {
            (Some(code), _) => Some(Ok(code)),
            (None, Some(error)) if error == "access_denied" => {
                Some(Err(t!("youtube.not_allowed").into_owned()))
            }
            (None, error) => Some(Err(error?)),
        }
    }
}

/// Tells Google to forget the sign-in.
pub(crate) fn revoke(account: &Account, servers: &Servers) -> Result<(), String> {
    let answer = agent()
        .post(&servers.revoke)
        .send_form([("token", account.refresh_token.as_str())]);
    let answer = Answer::read(answer)?;
    // 400: already revoked.
    match answer.status {
        200 | 400 => Ok(()),
        _ => Err(answer.error()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Video {
    pub(crate) file: PathBuf,
    pub(crate) title: String,
    pub(crate) options: Options,
    /// UTC, as `2027-01-31T18:30:00Z`; only with `Visibility::Scheduled`.
    pub(crate) publish_at: Option<String>,
    pub(crate) thumbnail: Option<PathBuf>,
}

pub(crate) fn tags(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(|tag| tag.trim().trim_start_matches('#').trim())
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect()
}

/// As YouTube counts them: a tag with a space gets two quotes, and commas join.
pub(crate) fn tags_length(tags: &[String]) -> usize {
    let own = |tag: &String| tag.chars().count() + if tag.contains(' ') { 2 } else { 0 };
    tags.iter().map(own).sum::<usize>() + tags.len().saturating_sub(1)
}

fn metadata(video: &Video) -> Value {
    let options = &video.options;
    let privacy = match options.visibility {
        Visibility::Public => "public",
        Visibility::Unlisted => "unlisted",
        // YouTube publishes a scheduled video by itself, from private.
        Visibility::Private | Visibility::Scheduled => "private",
    };
    let mut status = json!({
        "privacyStatus": privacy,
        "selfDeclaredMadeForKids": options.made_for_kids,
        "containsSyntheticMedia": options.altered_content,
    });
    if options.visibility == Visibility::Scheduled {
        status["publishAt"] = json!(video.publish_at);
    }
    json!({
        "snippet": {
            "title": video.title.trim(),
            "description": options.description,
            "tags": tags(&options.tags),
            "categoryId": options.category.to_string(),
        },
        "status": status,
        "paidProductPlacementDetails": { "hasPaidProductPlacement": options.paid_promotion },
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Uploaded {
    pub(crate) id: String,
    /// The video is up, its thumbnail is not.
    pub(crate) thumbnail_error: Option<String>,
}

enum Failure {
    /// Worth another try.
    Passing(String),
    Final(String),
}

struct Uploader<'a> {
    client: &'a Client,
    account: &'a Account,
    servers: &'a Servers,
    token: Option<(String, Instant)>,
    cancel: &'a AtomicBool,
}

/// Uploads `video`, carrying on after a lost connection. `progress` gets the
/// share sent, and whether it waits for the connection to come back.
pub(crate) fn upload(
    client: &Client,
    account: &Account,
    video: &Video,
    servers: &Servers,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32, bool),
) -> Result<Uploaded, String> {
    let mut uploader = Uploader {
        client,
        account,
        servers,
        token: None,
        cancel,
    };
    let mut file = File::open(&video.file).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let session = uploader.retry(
        |uploader| uploader.start(video, size),
        || progress(0.0, true),
    )?;
    let sent = Cell::new(0);
    let share = || sent.get() as f32 / size.max(1) as f32;
    let id = loop {
        progress(share(), false);
        let mut ask_first = false;
        let step = uploader.retry(
            |uploader| {
                // A lost answer: YouTube may have more than it could tell.
                if std::mem::replace(&mut ask_first, true) {
                    match uploader.put(&session, &[], format!("bytes */{size}"))? {
                        Step::Received(received) => sent.set(received.unwrap_or(0)),
                        done => return Ok(done),
                    }
                }
                let from = sent.get();
                let mut chunk = vec![0; CHUNK.min(size.saturating_sub(from)) as usize];
                if chunk.is_empty() {
                    return Err(Failure::Passing("YouTube has all of it already".into()));
                }
                file.seek(SeekFrom::Start(from))
                    .and_then(|_| file.read_exact(&mut chunk))
                    .map_err(|e| Failure::Final(e.to_string()))?;
                let range = format!("bytes {from}-{}/{size}", from + chunk.len() as u64 - 1);
                match uploader.put(&session, &chunk, range)? {
                    Step::Received(received) if received.unwrap_or(0) <= from => {
                        Err(Failure::Passing("nothing was received".into()))
                    }
                    step => Ok(step),
                }
            },
            || progress(share(), true),
        )?;
        match step {
            Step::Received(received) => sent.set(received.unwrap_or(0)),
            Step::Done(id) => break id,
        }
    };
    progress(1.0, false);
    let thumbnail_error = video.thumbnail.as_ref().and_then(|picture| {
        uploader
            .retry(|uploader| uploader.set_thumbnail(&id, picture), || ())
            .err()
    });
    Ok(Uploaded {
        id,
        thumbnail_error,
    })
}

enum Step {
    Received(Option<u64>),
    Done(String),
}

impl Uploader<'_> {
    fn retry<T>(
        &mut self,
        mut attempt: impl FnMut(&mut Self) -> Result<T, Failure>,
        mut waiting: impl FnMut(),
    ) -> Result<T, String> {
        for failures in 0.. {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            match attempt(self) {
                Ok(done) => return Ok(done),
                Err(Failure::Final(error)) => return Err(error),
                Err(Failure::Passing(error)) if failures + 1 == MAX_FAILURES => return Err(error),
                Err(Failure::Passing(_)) => waiting(),
            }
            let until = Instant::now() + self.servers.retry_unit * 2u32.pow(failures.min(6));
            while Instant::now() < until && !self.cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50).min(self.servers.retry_unit));
            }
        }
        Err(t!("youtube.cancelled").into_owned())
    }

    fn authorization(&mut self) -> Result<String, Failure> {
        if let Some((token, until)) = &self.token
            && Instant::now() < *until
        {
            return Ok(format!("Bearer {token}"));
        }
        let answer = agent().post(&self.servers.token).send_form([
            ("client_id", self.client.id.as_str()),
            ("client_secret", &self.client.secret),
            ("refresh_token", &self.account.refresh_token),
            ("grant_type", "refresh_token"),
        ]);
        let json = self.check(Answer::read(answer), |answer| {
            // `invalid_grant`: the access was taken away on Google's side.
            if answer.body.contains("invalid_grant") {
                Failure::Final(t!("youtube.sign_in_again").into_owned())
            } else {
                Failure::Final(answer.error())
            }
        })?;
        let json = json.json().map_err(Failure::Final)?;
        let token = json["access_token"].as_str().unwrap_or_default().to_owned();
        let secs = json["expires_in"].as_u64().unwrap_or(3600);
        let until = Instant::now() + Duration::from_secs(secs.saturating_sub(120));
        self.token = Some((token.clone(), until));
        Ok(format!("Bearer {token}"))
    }

    fn check(
        &mut self,
        answer: Result<Answer, String>,
        refused: impl Fn(&Answer) -> Failure,
    ) -> Result<Answer, Failure> {
        let answer = answer.map_err(Failure::Passing)?;
        match answer.status {
            200..=299 | 308 => Ok(answer),
            401 if self.token.take().is_some() => Err(Failure::Passing(answer.error())),
            408 | 429 | 500..=599 => Err(Failure::Passing(answer.error())),
            _ => Err(refused(&answer)),
        }
    }

    fn start(&mut self, video: &Video, size: u64) -> Result<String, Failure> {
        let url = format!(
            "{}/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status,paidProductPlacementDetails&notifySubscribers={}",
            self.servers.api, video.options.notify_subscribers
        );
        let answer = agent()
            .post(url)
            .header("Authorization", self.authorization()?)
            .header("Content-Type", "application/json; charset=UTF-8")
            .header("X-Upload-Content-Length", size.to_string())
            .header("X-Upload-Content-Type", "video/*")
            .send(metadata(video).to_string());
        self.check(Answer::read(answer), |a| Failure::Final(a.error()))?
            .location
            .ok_or_else(|| Failure::Final("YouTube gave no place to upload to".into()))
    }

    fn put(&mut self, session: &str, data: &[u8], range: String) -> Result<Step, Failure> {
        let answer = agent()
            .put(session)
            .header("Authorization", self.authorization()?)
            .header("Content-Range", range)
            .header("Content-Type", "video/*")
            .send(data);
        let answer = self.check(Answer::read(answer), |a| Failure::Final(a.error()))?;
        if answer.status == 308 {
            return Ok(Step::Received(answer.received));
        }
        let video = answer.json().map_err(Failure::Final)?;
        video["id"]
            .as_str()
            .map(|id| Step::Done(id.to_owned()))
            .ok_or_else(|| Failure::Final("YouTube gave no video".into()))
    }

    fn set_thumbnail(&mut self, id: &str, picture: &Path) -> Result<(), Failure> {
        let data = fs::read(picture).map_err(|e| Failure::Final(e.to_string()))?;
        let kind = if data.starts_with(b"\x89PNG") {
            "image/png"
        } else {
            "image/jpeg"
        };
        let url = format!(
            "{}/upload/youtube/v3/thumbnails/set?uploadType=media&videoId={}",
            self.servers.api,
            percent(id)
        );
        let answer = agent()
            .post(url)
            .header("Authorization", self.authorization()?)
            .header("Content-Type", kind)
            .send(&data[..]);
        self.check(Answer::read(answer), |a| Failure::Final(a.error()))
            .map(drop)
    }
}

#[cfg(test)]
#[path = "tests/youtube.rs"]
mod tests;
