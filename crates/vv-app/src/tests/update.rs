use super::*;
use std::net::TcpListener;
use vv_media::test_support::TempDir;

fn json(tag: &str, url: &str) -> serde_json::Value {
    serde_json::json!({
        "tag_name": tag,
        "body": "Intro\r\n\r\n## What's new\r\n- **Bold**: `code` text\r\n\r\nFrom build 5:\r\n- Old\r\n\r\n## Known limits\r\n- None",
        "assets": [
            { "name": "notes.txt" },
            {
                "name": "Frametane-0.8.9-windows-x64.zip",
                "browser_download_url": url,
                "size": 12,
                "digest": format!("sha256:{}", "A".repeat(64)),
            },
        ],
    })
}

const URL: &str = "https://github.com/IndianNaked/Frametane/releases/download/windows-0.8.9-8/Frametane-0.8.9-windows-x64.zip";

/// Answers one request with `body`, and returns its address.
fn serve(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).unwrap();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });
    address
}

#[test]
fn builds_are_ordered_by_version_then_number() {
    let build = |tag| Build::from_tag(tag).unwrap();
    assert!(build("windows-0.8.9-10") > build("windows-0.8.9-9"));
    assert!(build("windows-0.10.0-1") > build("windows-0.9.9-30"));
    assert_eq!(Build::current().number, BUILD);
    for tag in [
        "v0.8.9",
        "windows-0.8-1",
        "windows-0.8.9",
        "windows-0.8.9.1-2",
    ] {
        assert_eq!(Build::from_tag(tag), None, "{tag}");
    }
}

#[test]
fn a_release_is_read_with_its_own_news_only() {
    let api = serve(json("windows-0.8.9-8", URL).to_string().into_bytes());
    let release = latest_release(&api).unwrap().unwrap();
    assert_eq!(release.build.number, 8);
    assert_eq!(release.news, ["Bold: code text"]);
    assert_eq!(release.sha256, "a".repeat(64));
}

#[test]
fn a_package_from_elsewhere_or_without_a_hash_is_refused() {
    assert!(read_release(&json("windows-0.8.9-8", "https://example.com/a.zip")).is_none());
    let mut release = json("windows-0.8.9-8", URL);
    release["assets"][1]["digest"] = serde_json::Value::Null;
    assert!(read_release(&release).is_none());
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

/// The folder of a build in use and one staged beside it.
fn staged(dir: &Path) -> Staged {
    let folder = dir.join("app");
    let files = folder.join(WORK).join("new").join("Frametane");
    write(&folder.join(PROGRAM), "old");
    write(&folder.join("a.dll"), "old");
    write(&folder.join("mine.txt"), "mine");
    write(&files.join(PROGRAM), "new");
    write(&files.join("a.dll"), "new");
    write(&files.join("b.dll"), "new");
    Staged { folder, files }
}

#[test]
fn installing_keeps_the_previous_build_and_the_files_of_the_user() {
    let dir = TempDir::new("vv-update-install");
    let staged = staged(&dir);
    let folder = &staged.folder;
    write(&folder.join(PREVIOUS).join("older.dll"), "older");
    install(&staged).unwrap();
    for name in [PROGRAM, "a.dll", "b.dll"] {
        assert_eq!(read(folder.join(name)), "new");
    }
    assert_eq!(read(folder.join("mine.txt")), "mine");
    assert_eq!(read(folder.join(PREVIOUS).join(PROGRAM)), "old");
    assert!(!folder.join(PREVIOUS).join("older.dll").exists());
    assert!(!folder.join(WORK).exists());
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_moved_leaves_the_build_as_it_was() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new("vv-update-rollback");
    let staged = staged(&dir);
    let folder = &staged.folder;
    let held = File::options()
        .read(true)
        .share_mode(0)
        .open(folder.join(PROGRAM))
        .unwrap();
    assert!(install(&staged).is_err());
    drop(held);
    assert_eq!(read(folder.join(PROGRAM)), "old");
    assert_eq!(read(folder.join("a.dll")), "old");
    assert!(!folder.join("b.dll").exists());
    assert_eq!(read(staged.files.join("a.dll")), "new");
}

#[cfg(windows)]
#[test]
fn a_download_is_checked_then_unpacked() {
    let dir = TempDir::new("vv-update-download");
    write(&dir.join("Frametane").join(PROGRAM), "new");
    let tar = Command::new(r"C:\Windows\System32\tar.exe")
        .args(["-a", "-cf", "p.zip", "Frametane"])
        .current_dir(&*dir)
        .status();
    assert!(tar.unwrap().success());
    let package = fs::read(dir.join("p.zip")).unwrap();
    let folder = dir.join("app è !");
    fs::create_dir(&folder).unwrap();
    let hash: String = Sha256::digest(&package)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let release = |sha256: String| Release {
        build: Build::current(),
        news: Vec::new(),
        url: serve(package.clone()),
        size: package.len() as u64,
        sha256,
    };

    assert!(download(&release("0".repeat(64)), &folder, |_| true).is_err());
    assert!(!folder.join(WORK).join(PACKAGE).exists());
    assert!(download(&release(hash.clone()), &folder, |_| false).is_err());

    let staged = download(&release(hash), &folder, |_| true).unwrap();
    assert_eq!(read(staged.files.join(PROGRAM)), "new");
    install(&staged).unwrap();
    assert_eq!(read(folder.join(PROGRAM)), "new");
}
