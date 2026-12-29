use super::*;

#[test]
fn the_former_folder_is_taken_over_once_and_left_as_it_was() {
    let base = std::env::temp_dir().join(format!("vv-dirs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (former, new) = (base.join(FORMER), base.join(APP));
    std::fs::create_dir_all(former.join("library/files")).unwrap();
    std::fs::write(former.join("settings.json"), b"{}").unwrap();
    let big = vec![7; 2 << 20];
    std::fs::write(former.join("library/files/a.mp4"), &big).unwrap();
    // Left by a start that was interrupted.
    std::fs::create_dir_all(base.join("frametane.partial/junk")).unwrap();

    adopt(&former, &new).unwrap();
    assert_eq!(std::fs::read(new.join("settings.json")).unwrap(), b"{}");
    assert_eq!(std::fs::read(new.join("library/files/a.mp4")).unwrap(), big);
    assert!(!new.join("junk").exists() && !base.join("frametane.partial").exists());

    std::fs::write(new.join("settings.json"), b"changed").unwrap();
    std::fs::remove_file(new.join("library/files/a.mp4")).unwrap();
    adopt(&former, &new).unwrap();
    assert_eq!(
        std::fs::read(new.join("settings.json")).unwrap(),
        b"changed"
    );
    assert_eq!(std::fs::read(former.join("settings.json")).unwrap(), b"{}");
    assert_eq!(
        std::fs::read(former.join("library/files/a.mp4")).unwrap(),
        big
    );
    std::fs::remove_dir_all(&base).unwrap();
}
