use std::collections::BTreeSet;

use super::*;

#[test]
fn every_command_is_an_action_with_its_pictures() {
    let folder = std::env::temp_dir().join(format!("frametane-deck-{}", std::process::id()));
    write_files(&folder).unwrap();
    let text = std::fs::read_to_string(folder.join("manifest.json")).unwrap();
    let manifest: Value = serde_json::from_str(&text).unwrap();
    let actions = manifest["Actions"].as_array().unwrap();
    assert_eq!(actions.len(), Action::ALL.len());

    let mut ids = BTreeSet::new();
    for action in actions {
        let id = action["UUID"].as_str().unwrap();
        assert!(ids.insert(id), "{id} twice");
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c);
        assert!(id.chars().all(allowed), "{id}");
        // How the plugin finds the command.
        let command = id.rsplit_once('.').unwrap().1.replace('-', "_");
        let command = Action::from_id(&command).expect("a command");

        let states = action["States"].as_array().unwrap();
        assert_eq!(states.len(), if is_toggle(command) { 2 } else { 1 });
        let pictures = states.iter().map(|s| &s["Image"]).chain([&action["Icon"]]);
        for picture in pictures {
            let file = folder.join(format!("{}.svg", picture.as_str().unwrap()));
            assert!(file.is_file(), "{}", file.display());
        }
        let lines: Vec<&str> = states[0]["Title"].as_str().unwrap().split('\n').collect();
        assert!(lines.len() <= 3, "{lines:?}");
    }
    for file in ["plugin.png", "plugin@2x.png", "category.svg"] {
        assert!(folder.join(file).is_file(), "{file}");
    }

    let plugins = folder.join("Plugins");
    assert_eq!(status_in(&plugins), Status::NotInstalled);
    let installed = plugins.join(format!("{UUID}.sdPlugin"));
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::copy(
        folder.join("manifest.json"),
        installed.join("manifest.json"),
    )
    .unwrap();
    assert_eq!(status_in(&plugins), Status::Installed);
    std::fs::write(installed.join("manifest.json"), r#"{"Version":"0.1.0.1"}"#).unwrap();
    assert_eq!(status_in(&plugins), Status::Outdated);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn long_titles_wrap() {
    assert_eq!(wrap("Undo"), "Undo");
    assert_eq!(wrap("Dividi tutte le tracce"), "Dividi\ntutte le\ntracce");
}

#[cfg(windows)]
#[test]
fn the_package_holds_the_plugin_folder() {
    let work = std::env::temp_dir().join(format!("frametane-pack-{}", std::process::id()));
    let program = std::env::current_exe().unwrap();
    let package = pack(&work, &program).unwrap();
    let bytes = std::fs::read(&package).unwrap();
    assert!(bytes.starts_with(b"PK"));
    let name = format!("{UUID}.sdPlugin/manifest.json");
    assert!(bytes.windows(name.len()).any(|w| w == name.as_bytes()));
    std::fs::remove_dir_all(work).unwrap();
}
