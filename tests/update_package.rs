//! Probiert das Update mit dem fertigen Paket aus, bevor es veroeffentlicht wird.
//! Die Release-Pipeline setzt OPENGAMEBAR_PACKAGE und OPENGAMEBAR_TAG.
use opengamebar::update;
use std::path::Path;
use std::process::Command;

#[test]
fn paket_ersetzt_eine_alte_version() {
    let (Ok(package), Ok(tag)) = (std::env::var("OPENGAMEBAR_PACKAGE"), std::env::var("OPENGAMEBAR_TAG")) else { return };
    let package = Path::new(&package);
    // Tag, Programmversion und Dateiname muessen zu dem passen, was der Updater sucht
    assert_eq!(tag, format!("v{}", update::CURRENT));
    assert_eq!(package.file_name().unwrap().to_str().unwrap(), update::package_name(&tag));

    let app = std::env::temp_dir().join(format!("ogb-package-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(&app).unwrap();
    let ogb = app.join(format!("ogb{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&ogb, "alte Version").unwrap();
    std::fs::write(app.join("config.json"), "{}").unwrap();

    // beschaedigtes Paket: nichts aendert sich
    assert!(update::install_file(package, &tag, &"0".repeat(64), &app).is_err());
    assert_eq!(std::fs::read(&ogb).unwrap(), b"alte Version");

    let sum = update::sha256(package).unwrap();
    update::install_file(package, &tag, &sum, &app).unwrap();
    let out = Command::new(&ogb).arg("version").output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains(&format!("\"{}\"", update::CURRENT)));
    assert!(app.join(format!("opengamebar{}", std::env::consts::EXE_SUFFIX)).is_file());
    assert_eq!(std::fs::read(app.join("config.json")).unwrap(), b"{}");
    let _ = std::fs::remove_dir_all(app);
}
