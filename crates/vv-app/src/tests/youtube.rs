use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use vv_media::test_support::TempDir;

#[derive(Default)]
struct Google {
    received: Vec<u8>,
    metadata: Value,
    query: String,
    thumbnail: usize,
    tokens: usize,
    /// Chunks after which the answer is lost, though the data arrived.
    drop_after: Vec<usize>,
    chunks: usize,
    refuse: bool,
    revoked: bool,
}

fn client() -> Client {
    Client::new("me.apps.googleusercontent.com", "secret").unwrap()
}

fn account() -> Account {
    Account {
        refresh_token: "refresh".into(),
        channel: "Me".into(),
    }
}

/// A stand-in for Google on this computer.
fn serve() -> (Arc<Mutex<Google>>, Servers) {
    let google = Arc::new(Mutex::new(Google::default()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let servers = Servers {
        accounts: format!("{base}/auth"),
        token: format!("{base}/token"),
        revoke: format!("{base}/revoke"),
        api: base.clone(),
        retry_unit: Duration::from_millis(1),
    };
    let state = google.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut headers = HashMap::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let Some((name, value)) = line.trim().split_once(':') else {
                    break;
                };
                headers.insert(name.to_lowercase(), value.trim().to_owned());
            }
            let length = headers
                .get("content-length")
                .map_or(0, |l| l.parse().unwrap());
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let target = request.split(' ').nth(1).unwrap();
            let mut google = state.lock().unwrap();
            if let Some((status, extra, text)) = google.answer(target, &headers, &body, &base) {
                let _ = write!(
                    &stream,
                    "HTTP/1.1 {status} X\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        }
    });
    (google, servers)
}

impl Google {
    fn answer(
        &mut self,
        target: &str,
        headers: &HashMap<String, String>,
        body: &[u8],
        base: &str,
    ) -> Option<(u16, String, String)> {
        let text = String::from_utf8_lossy(body).into_owned();
        let ok = |json: Value| Some((200, String::new(), json.to_string()));
        if target == "/token" {
            self.tokens += 1;
            return ok(json!({
                "access_token": "access", "refresh_token": "refresh",
                "expires_in": 3600, "scope": SCOPES, "sent": text,
            }));
        }
        if target == "/revoke" {
            self.revoked = text == "token=refresh";
            return ok(json!({}));
        }
        assert_eq!(headers["authorization"], "Bearer access");
        if self.refuse {
            let error = json!({ "error": { "message": "The API is not enabled." } });
            return Some((403, String::new(), error.to_string()));
        }
        if target.starts_with("/youtube/v3/channels") {
            return ok(json!({ "items": [{ "snippet": { "title": "My channel" } }] }));
        }
        if target.starts_with("/upload/youtube/v3/thumbnails") {
            self.thumbnail = body.len();
            return ok(json!({}));
        }
        if target.starts_with("/upload/youtube/v3/videos") {
            self.query = target.to_owned();
            self.metadata = serde_json::from_str(&text).unwrap();
            return Some((200, format!("Location: {base}/session\r\n"), String::new()));
        }
        assert_eq!(target, "/session");
        let (range, size) = headers["content-range"]["bytes ".len()..]
            .split_once('/')
            .unwrap();
        let size: usize = size.parse().unwrap();
        if let Some((start, _)) = range.split_once('-') {
            assert_eq!(start.parse::<usize>().unwrap(), self.received.len());
            self.received.extend(body);
            self.chunks += 1;
            if self.drop_after.contains(&self.chunks) {
                return None;
            }
        }
        if self.received.len() == size {
            return ok(json!({ "id": "abc" }));
        }
        let range = match self.received.len() {
            0 => String::new(),
            n => format!("Range: bytes=0-{}\r\n", n - 1),
        };
        Some((308, range, String::new()))
    }
}

fn video(dir: &TempDir, bytes: usize) -> (Video, Vec<u8>) {
    let data: Vec<u8> = (0..bytes).map(|i| (i % 251) as u8).collect();
    let file = dir.join("video.mp4");
    fs::write(&file, &data).unwrap();
    let video = Video {
        file,
        title: " My clip ".into(),
        options: Options {
            tags: "game, #clip ,,two words".into(),
            visibility: Visibility::Scheduled,
            notify_subscribers: false,
            ..Default::default()
        },
        publish_at: Some("2027-01-31T18:30:00Z".into()),
        thumbnail: None,
    };
    (video, data)
}

fn send(video: &Video, servers: &Servers) -> Result<Uploaded, String> {
    let go = AtomicBool::new(false);
    upload(&client(), &account(), video, servers, &go, |_, _| {})
}

#[test]
fn a_video_arrives_whole_even_when_answers_get_lost() {
    let dir = TempDir::new("vv-app-youtube");
    let (google, servers) = serve();
    google.lock().unwrap().drop_after = vec![1, 3];
    let (mut video, data) = video(&dir, 2 * CHUNK as usize + 12_345);
    let picture = dir.join("thumbnail.png");
    fs::write(&picture, b"\x89PNG picture").unwrap();
    video.thumbnail = Some(picture);
    let uploaded = send(&video, &servers).unwrap();
    let google = google.lock().unwrap();
    assert_eq!(
        (uploaded.id.as_str(), uploaded.thumbnail_error),
        ("abc", None)
    );
    assert!(google.received == data);
    assert_eq!(google.thumbnail, 12);
    assert_eq!(google.tokens, 1);
    assert!(google.query.contains("notifySubscribers=false"));
    let sent = &google.metadata;
    assert_eq!(sent["snippet"]["title"], "My clip");
    assert_eq!(
        sent["snippet"]["tags"],
        json!(["game", "clip", "two words"])
    );
    assert_eq!(sent["status"]["privacyStatus"], "private");
    assert_eq!(sent["status"]["publishAt"], "2027-01-31T18:30:00Z");
}

#[test]
fn only_a_scheduled_video_has_a_publish_time() {
    let dir = TempDir::new("vv-app-youtube");
    let (mut video, _) = video(&dir, 1);
    video.options.visibility = Visibility::Public;
    let sent = metadata(&video);
    assert_eq!(sent["status"]["privacyStatus"], "public");
    assert!(sent["status"].get("publishAt").is_none());
}

#[test]
fn a_refusal_is_told_at_once_and_a_cancel_stops() {
    let dir = TempDir::new("vv-app-youtube");
    let (google, servers) = serve();
    let (video, _) = video(&dir, 10);
    google.lock().unwrap().refuse = true;
    assert_eq!(
        send(&video, &servers).unwrap_err(),
        "The API is not enabled."
    );
    let stop = AtomicBool::new(true);
    assert!(upload(&client(), &account(), &video, &servers, &stop, |_, _| {}).is_err());
    assert!(google.lock().unwrap().received.is_empty());
}

fn browse(address: &str, target: &str) -> String {
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn the_browser_brings_the_sign_in_back() {
    let (google, servers) = serve();
    let sign_in = SignIn::new(client(), servers.clone()).unwrap();
    let value = |name: &str| {
        let query = sign_in.url.split_once('?').unwrap().1;
        let pair = query
            .split('&')
            .find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        unpercent(pair.unwrap())
    };
    assert_eq!(
        value("code_challenge"),
        base64_url(&Sha256::digest(&sign_in.verifier))
    );
    assert_eq!(value("scope"), SCOPES);
    let (address, state) = (value("redirect_uri").replace("http://", ""), value("state"));
    let go = AtomicBool::new(false);
    let account = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| sign_in.finish(&go));
        assert!(browse(&address, "/favicon.ico").starts_with("HTTP/1.1 404"));
        assert!(browse(&address, "/?state=forged&code=x").starts_with("HTTP/1.1 404"));
        let done = browse(&address, &format!("/?state={state}&code=4%2Fabc&scope=x"));
        assert!(done.starts_with("HTTP/1.1 200"));
        waiting.join().unwrap().unwrap()
    });
    assert_eq!(account.channel, "My channel");
    revoke(&account, &servers).unwrap();
    assert!(google.lock().unwrap().revoked);
}

#[test]
fn the_sign_in_is_saved_unreadable() {
    let dir = TempDir::new("vv-app-youtube");
    let path = dir.join("config").join("youtube");
    let store = Store {
        client: Some(client()),
        account: Some(account()),
        ..Default::default()
    };
    store.save_to(&path).unwrap();
    assert!(Store::load_from(&path) == store);
    #[cfg(windows)]
    {
        let saved = fs::read(&path).unwrap();
        assert!(!saved.windows(7).any(|w| w == b"refresh"));
    }
    fs::write(&path, b"broken").unwrap();
    assert!(Store::load_from(&path) == Store::default());
}

#[test]
fn the_key_file_of_google_is_read() {
    let file = |kind: &str| {
        let key = json!({ "client_id": "1-a.apps.googleusercontent.com", "client_secret": "s" });
        json!({ kind: key }).to_string()
    };
    let key = Client::from_json(&file("installed")).unwrap();
    assert_eq!(
        (key.id.as_str(), key.secret.as_str()),
        ("1-a.apps.googleusercontent.com", "s")
    );
    assert_eq!(Client::from_json(&file("web")), None);
    assert_eq!(Client::from_json("no"), None);
}

#[test]
fn texts_are_encoded_as_the_standards_say() {
    assert_eq!(base64_url(b"\xfb\xff\xfe"), "-__-");
    assert_eq!(base64_url(b"fo"), "Zm8");
    assert_eq!(base64_url(b"f"), "Zg");
    assert_eq!(percent("a b/è"), "a%20b%2F%C3%A8");
    assert_eq!(unpercent("a+b%2F%C3%A8%"), "a b/è%");
    assert_eq!(tags_length(&tags("ab, c d")), 2 + 1 + 5);
}
