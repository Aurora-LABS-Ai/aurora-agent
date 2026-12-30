//! On a made-up registry key and folder: nothing of the person's is touched.

use super::*;

struct Made {
    place: Place,
    _dir: tempfile::TempDir,
}

impl Drop for Made {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.place.key_prefix);
    }
}

fn made() -> Made {
    let dir = tempfile::tempdir().unwrap();
    let unique = dir.path().file_name().unwrap().to_string_lossy().trim_start_matches('.').to_string();
    let place = Place {
        key_prefix: format!(r"Software\AuroraNativeTest-{unique}"),
        bin: dir.path().join("bin"),
        announce: false,
    };
    assert!(!place.key_prefix.is_empty() && place.bin.starts_with(dir.path()));
    Made { place, _dir: dir }
}

fn path_of(place: &Place) -> Option<String> {
    place.value("Environment", "Path").unwrap()
}

#[test]
fn the_command_is_installed_put_on_path_once_and_removed_whole() {
    let made = made();
    let ours = Path::new(r"C:\Made Up\aurora.exe");
    made.place.set_value("Environment", "Path", r"C:\one;C:\two").unwrap();
    assert_eq!(made.place.command(ours).unwrap().state, "none");

    made.place.install_command(ours).unwrap();
    made.place.install_command(ours).unwrap();
    let found = made.place.command(ours).unwrap();
    assert_eq!((found.state, found.program.as_deref()), ("ours", Some(r"C:\Made Up\aurora.exe")));
    let bin = made.place.bin.to_string_lossy().to_string();
    assert_eq!(path_of(&made.place), Some(format!(r"C:\one;C:\two;{bin}")));

    made.place.remove_command(ours).unwrap();
    assert_eq!(made.place.command(ours).unwrap().state, "none");
    assert_eq!(path_of(&made.place).as_deref(), Some(r"C:\one;C:\two"));
    assert!(!made.place.bin.join("agw.cmd").exists());
}

#[test]
fn another_auroras_command_comes_back_on_remove_and_its_path_stays() {
    let made = made();
    let theirs = Path::new(r"C:\Today\aurora.exe");
    let ours = Path::new(r"C:\Native\aurora.exe");
    std::fs::create_dir_all(&made.place.bin).unwrap();
    std::fs::write(made.place.bin.join("aurora.cmd"), script(theirs)).unwrap();
    made.place.set_value("Environment", "Path", &made.place.bin.to_string_lossy()).unwrap();
    assert_eq!(made.place.command(ours).unwrap().state, "other");

    made.place.install_command(ours).unwrap();
    made.place.remove_command(ours).unwrap();
    assert_eq!(made.place.command(theirs).unwrap().state, "ours");
    assert_eq!(path_of(&made.place), Some(made.place.bin.to_string_lossy().to_string()));
}

#[test]
fn a_command_another_program_took_back_is_left_alone() {
    let made = made();
    let ours = Path::new(r"C:\Native\aurora.exe");
    made.place.install_command(ours).unwrap();
    // Today's Aurora re-points it at itself when it starts.
    std::fs::write(made.place.bin.join("aurora.cmd"), script(Path::new(r"C:\Today\aurora.exe"))).unwrap();
    assert!(made.place.remove_command(ours).is_err());
    assert_eq!(made.place.command(ours).unwrap().state, "other");
}

#[test]
fn the_menu_opens_the_folder_and_remove_puts_back_what_was_there() {
    let made = made();
    let window = Path::new(r"C:\Native\AuroraNative.exe");
    let directory = MENU[0].0;
    made.place.set_value(directory, "", "Open with Aurora").unwrap();
    made.place
        .set_value(&format!(r"{directory}\command"), "", r#""C:\Today\aurora.exe" "%1""#)
        .unwrap();
    assert_eq!(made.place.menu(window).unwrap().state, "other");

    made.place.install_menu(window).unwrap();
    assert_eq!(made.place.menu(window).unwrap().state, "ours");
    assert_eq!(
        made.place.menu_command(MENU[1].0).unwrap().as_deref(),
        Some(r#""C:\Native\AuroraNative.exe" --open "%V""#)
    );

    made.place.remove_menu(window).unwrap();
    assert_eq!(
        made.place.menu_command(directory).unwrap().as_deref(),
        Some(r#""C:\Today\aurora.exe" "%1""#)
    );
    // There was none for the background: none is left.
    assert_eq!(made.place.menu_command(MENU[1].0).unwrap(), None);
}
