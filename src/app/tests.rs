//! The window driven headlessly: real clicks and key presses against real archives.
//! Set LINRAR_SHOTS=<folder> to also save screenshots.
use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::fs;

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn tmp(tag: &str) -> Tmp {
    let n = SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("gui-{tag}-{n}"));
    fs::create_dir_all(d.join("src/docs/deep")).unwrap();
    fs::write(d.join("src/docs/readme.txt"), "hello\n").unwrap();
    fs::write(d.join("src/docs/deep/photo.png"), vec![7u8; 4000]).unwrap();
    fs::write(d.join("src/run.sh"), "echo hi\n").unwrap();
    fs::write(d.join("src/notes.md"), "notes\n").unwrap();
    Tmp(d)
}

fn make(t: &Tmp, name: &str, password: &str) -> PathBuf {
    let arc = t.0.join(name);
    let format = Format::detect(&arc).unwrap_or(if name.ends_with("7z") { Format::SevenZ } else { Format::Zip });
    let method = if format == Format::Zip { Method::Deflate } else { Method::Lzma2 };
    let o = CreateOpts { format, level: 5, password: password.into(), method, filter: Filter::None };
    let srcs: Vec<PathBuf> = ["docs", "run.sh", "notes.md"].iter().map(|n| t.0.join("src").join(n)).collect();
    archive::create(&srcs, &arc, &o, &Progress::default()).unwrap();
    arc
}

type H = Harness<'static, App>;

fn harness(arc: Option<PathBuf>) -> H { launched(Launch::Window(arc)) }

fn launched(what: Launch) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1474.0, 1067.0))
        .with_accessibility_check(false)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), App::new(what));
    wait(&mut h);
    h
}

/// Run frames until the background work is over and the listing has arrived.
fn wait(h: &mut H) {
    for _ in 0..2000 {
        h.step();
        let s = h.state();
        if s.busy.is_none() && (s.archive.is_none() || s.format.is_some() || s.dialog != Dialog::None) {
            h.step();
            h.step();
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("still busy: {}", h.state().status);
}

fn click(h: &mut H, label: &str) {
    // a dialog title can carry the same text as its button: prefer the button
    let button = h.query_all_by_role_and_label(egui::accesskit::Role::Button, label).next();
    match button {
        Some(b) => b.click(),
        None => h.get_by_label(label).click(),
    }
    h.step();
    wait(h);
}

fn key(h: &mut H, k: egui::Key) {
    h.key_press(k);
    h.step();
    wait(h);
}

fn names(h: &H) -> Vec<String> {
    let mut v: Vec<String> = h.state().entries.iter().map(|x| x.path.trim_end_matches('/').to_string()).collect();
    v.sort();
    v
}

/// The archive's entries as the engine sees them on disk.
fn on_disk(arc: &Path, pw: &str) -> Vec<String> {
    let mut v: Vec<String> = archive::list(arc, pw).unwrap().1.iter().map(|x| x.path.trim_end_matches('/').to_string()).collect();
    v.sort();
    v
}

fn shot(h: &mut H, name: &str) {
    let Ok(dir) = std::env::var("LINRAR_SHOTS") else { return };
    match h.render() {
        Ok(img) => img.save(Path::new(&dir).join(format!("{name}.png"))).unwrap(),
        Err(x) => eprintln!("no screenshot: {x}"),
    }
}

fn select(h: &mut H, path: &str) {
    let s = h.state_mut();
    let found = s.entries.iter().find(|x| x.path.trim_end_matches('/') == path).unwrap_or_else(|| panic!("no entry {path}")).path.clone();
    s.selected = HashSet::from([found]);
    h.step();
}

#[test]
fn browse_select_delete_rename_and_new_folder() {
    for name in ["a.7z", "a.zip", "a.tar.gz"] {
        let t = tmp("edit");
        let arc = make(&t, name, "");
        let mut h = harness(Some(arc.clone()));
        shot(&mut h, "main");
        // double click opens a folder, Backspace leaves it
        click(&mut h, "docs");
        key(&mut h, egui::Key::Enter);
        assert_eq!(h.state().cwd, "docs/", "{name}");
        key(&mut h, egui::Key::Backspace);
        assert_eq!(h.state().cwd, "", "{name}");

        click(&mut h, "notes.md");
        assert_eq!(h.state().selected.len(), 1);
        key(&mut h, egui::Key::Delete);
        assert_eq!(h.state().dialog, Dialog::ConfirmDelete);
        shot(&mut h, "delete");
        key(&mut h, egui::Key::Enter);
        assert!(!on_disk(&arc, "").contains(&"notes.md".to_string()), "{name}: {}", h.state().status);

        // renaming a folder moves what is inside
        click(&mut h, "docs");
        key(&mut h, egui::Key::F2);
        assert!(matches!(h.state().dialog, Dialog::Rename { .. }));
        h.state_mut().dialog = Dialog::Rename { from: h.state().selected.iter().next().unwrap().clone(), to: "papers".into() };
        h.step();
        shot(&mut h, "rename");
        click(&mut h, "Rename");
        assert!(on_disk(&arc, "").contains(&"papers/deep/photo.png".to_string()), "{name}: {:?}", on_disk(&arc, ""));

        key(&mut h, egui::Key::F7);
        h.state_mut().dialog = Dialog::NewFolder { name: "empty".into() };
        h.step();
        click(&mut h, "Create folder");
        assert!(on_disk(&arc, "").contains(&"empty".to_string()), "{name}: {}", h.state().status);
    }
}

#[test]
fn add_into_the_shown_folder_and_drop() {
    let t = tmp("add");
    let arc = make(&t, "a.7z", "");
    fs::write(t.0.join("extra.txt"), "extra\n").unwrap();
    let mut h = harness(Some(arc.clone()));
    h.state_mut().enter("docs");
    h.state_mut().add_files(vec![t.0.join("extra.txt")]);
    wait(&mut h);
    assert!(names(&h).contains(&"docs/extra.txt".to_string()), "{}", h.state().status);
    assert_eq!(h.state().cwd, "docs/", "the folder stays open");
    fs::write(t.0.join("dropped.txt"), "d\n").unwrap();
    h.state_mut().dropped(vec![t.0.join("dropped.txt")]);
    h.step();
    h.step();
    shot(&mut h, "dropped");
    click(&mut h, "Add to archive");
    assert!(on_disk(&arc, "").contains(&"docs/dropped.txt".to_string()));
}

#[test]
fn folders_missing_from_the_archive_are_shown_and_selected_whole() {
    let t = tmp("implicit");
    let arc = t.0.join("a.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&arc).unwrap());
    z.start_file("top/mid/file.txt", zip::write::SimpleFileOptions::default()).unwrap();
    std::io::Write::write_all(&mut z, b"x").unwrap();
    z.finish().unwrap();
    let mut h = harness(Some(arc.clone()));
    assert_eq!(names(&h), ["top", "top/mid", "top/mid/file.txt"]);
    select(&mut h, "top");
    h.state_mut().extract_to = t.0.join("out").display().to_string();
    h.state_mut().start_extract();
    wait(&mut h);
    assert!(t.0.join("out/top/mid/file.txt").is_file(), "{}", h.state().status);
    h.state_mut().delete_selected();
    wait(&mut h);
    assert!(on_disk(&arc, "").is_empty());
}

#[test]
fn extract_asks_before_replacing() {
    let t = tmp("extract");
    let arc = make(&t, "a.7z", "");
    let out = t.0.join("out");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("notes.md"), "mine\n").unwrap();
    let mut h = harness(Some(arc));
    h.state_mut().extract_to = out.display().to_string();
    click(&mut h, "Extract");
    assert_eq!(h.state().dialog, Dialog::Conflicts { count: 1 });
    shot(&mut h, "conflicts");
    click(&mut h, "Keep both");
    assert_eq!(fs::read(out.join("notes.md")).unwrap(), b"mine\n", "{}", h.state().status);
    assert_eq!(fs::read(out.join("notes_1.md")).unwrap(), b"notes\n");
    assert_eq!(fs::read(out.join("docs/readme.txt")).unwrap(), b"hello\n");
}

#[test]
fn encrypted_archive_asks_and_recovers_from_a_wrong_password() {
    let t = tmp("enc");
    let arc = make(&t, "a.7z", "secret");
    let mut h = harness(Some(arc.clone()));
    assert!(matches!(h.state().dialog, Dialog::Password { .. }));
    shot(&mut h, "password");
    h.state_mut().password = "wrong".into();
    click(&mut h, "OK");
    assert!(matches!(h.state().dialog, Dialog::Password { .. }), "{}", h.state().status);
    h.state_mut().password = "secret".into();
    click(&mut h, "OK");
    assert!(!h.state().entries.is_empty(), "{}", h.state().status);
    // edits keep the names hidden
    select(&mut h, "notes.md");
    h.state_mut().delete_selected();
    wait(&mut h);
    assert!(archive::list(&arc, "").is_err(), "header must stay encrypted");
    assert!(!on_disk(&arc, "secret").contains(&"notes.md".to_string()));
}

#[test]
fn view_edit_and_put_back() {
    let t = tmp("view");
    let arc = make(&t, "a.zip", "");
    let mut h = harness(Some(arc.clone()));
    select(&mut h, "notes.md");
    key(&mut h, egui::Key::Enter);
    let file = h.state().watched[0].file.clone();
    assert_eq!(fs::read(&file).unwrap(), b"notes\n");
    std::thread::sleep(Duration::from_millis(600));
    fs::write(&file, "edited\n").unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    h.step();
    h.step();
    assert!(matches!(h.state().dialog, Dialog::Changed { .. }));
    shot(&mut h, "changed");
    click(&mut h, "Update");
    let out = t.0.join("out");
    archive::extract(&arc, &out, "", None, true, false, &Progress::default()).unwrap();
    assert_eq!(fs::read(out.join("notes.md")).unwrap(), b"edited\n");

    // a script needs a confirmation first
    select(&mut h, "run.sh");
    key(&mut h, egui::Key::Enter);
    assert!(matches!(h.state().dialog, Dialog::ConfirmOpen { .. }));
}

#[test]
fn archive_inside_archive_is_browsed_read_only() {
    let t = tmp("nested");
    let inner = make(&t, "inner.zip", "");
    let outer = t.0.join("outer.7z");
    let o = CreateOpts { format: Format::SevenZ, level: 1, password: String::new(), method: Method::Lzma2, filter: Filter::None };
    archive::create(&[inner], &outer, &o, &Progress::default()).unwrap();
    let mut h = harness(Some(outer.clone()));
    select(&mut h, "inner.zip");
    key(&mut h, egui::Key::Enter);
    assert!(names(&h).contains(&"notes.md".to_string()), "{}", h.state().status);
    assert!(h.state().read_only().is_some());
    shot(&mut h, "nested");
    key(&mut h, egui::Key::Backspace);
    assert_eq!(h.state().archive.as_deref(), Some(outer.as_path()));
    assert!(h.state().read_only().is_none());
}

#[test]
fn create_dialog_makes_volumes_with_hidden_names() {
    let t = tmp("create");
    let dest = t.0.join("made.7z");
    let mut h = harness(None);
    h.state_mut().dropped(vec![t.0.join("src/docs")]);
    h.step();
    assert_eq!(h.state().dialog, Dialog::Create);
    {
        let s = h.state_mut();
        s.c_dest = dest.display().to_string();
        s.c_password = "pw".into();
        s.c_password2 = "pw".into();
        s.c_encrypt_names = true;
        s.c_volume = "2k".into();
    }
    h.step();
    h.step();
    shot(&mut h, "create");
    click(&mut h, "Create");
    let first = t.0.join("made.7z.001");
    assert!(first.exists(), "{}", h.state().status);
    // the first volume opens as the archive inside
    h.state_mut().password = "pw".into();
    h.state_mut().open_archive(first);
    wait(&mut h);
    assert!(names(&h).contains(&"docs/readme.txt".to_string()), "{:?} {}", h.state().dialog, h.state().status);
    assert!(h.state().read_only().is_some());
}

#[test]
fn default_extract_folder_and_volume_sizes() {
    assert_eq!(default_folder(Path::new("/x/a.tar.gz")), Path::new("/x/a"));
    assert_eq!(default_folder(Path::new("/x/a.7z")), Path::new("/x/a"));
    assert_eq!(default_folder(Path::new("/x/noext")), Path::new("/x/noext_files"));
    assert_eq!(parse_volume(""), Ok(None));
    assert_eq!(parse_volume("100m"), Ok(Some(100 << 20)));
    assert!(parse_volume("0").is_err() && parse_volume("12q").is_err());
}

/// egui panics on a character its fonts lack, so drawing everything once is a real check.
#[test]
fn every_dialog_and_menu_can_be_drawn() {
    let t = tmp("draw");
    let arc = make(&t, "a.zip", "");
    let mut h = harness(Some(arc));
    select(&mut h, "docs");
    let dialogs = [
        Dialog::About, Dialog::Extract, Dialog::ConfirmDelete, Dialog::Hashes, Dialog::Bench, Dialog::Create,
        Dialog::Info("docs/".into()), Dialog::Info("notes.md".into()), Dialog::Message { title: "T".into(), text: "x".into() },
        Dialog::ConfirmOpen { entry: "run.sh".into() }, Dialog::Changed { index: 0 },
    ];
    for d in dialogs {
        h.state_mut().dialog = d.clone();
        h.step();
        h.step();
        let name = format!("{d:?}");
        shot(&mut h, &format!("dialog-{}", name.split([' ', '(']).next().unwrap().to_lowercase()));
    }
    h.state_mut().dialog = Dialog::About;
    h.step();
    click(&mut h, "Close dialog");
    assert_eq!(h.state().dialog, Dialog::None);
    for menu in ["File", "Edit", "Commands", "Help"] {
        click(&mut h, menu);
        if menu == "Edit" {
            shot(&mut h, "menu");
            assert!(h.query_by_label_contains("Select all").is_some(), "the Edit menu is open");
        }
        key(&mut h, egui::Key::Escape);
    }
    h.get_by_label("notes.md").click_secondary();
    h.step();
    h.step();
    shot(&mut h, "context");
    assert!(h.query_by_label("Rename…").is_some(), "context menu");
}

/// The first screen, to hold against the design (LINRAR_SHOTS).
#[test]
fn empty_window() {
    let mut h = harness(None);
    h.step();
    shot(&mut h, "empty");
    assert!(h.query_by_label("Open").is_some());
    // the smallest window the program allows
    h.set_size(egui::vec2(1300.0, 760.0));
    h.step();
    h.step();
    shot(&mut h, "narrow");
}

/// The empty "Create Archive" window, to hold against its design (LINRAR_SHOTS).
#[test]
fn empty_create_window() {
    let mut h = harness(None);
    h.state_mut().dialog = Dialog::Create;
    h.step();
    h.step();
    h.step();
    shot(&mut h, "create-empty");
    click(&mut h, "Create");
    assert_eq!(h.state().dialog, Dialog::Create, "nothing to create yet");
    click(&mut h, ".zip");
    assert_eq!(h.state().c_format, Format::Zip);
    click(&mut h, "Cancel");
    assert_eq!(h.state().dialog, Dialog::None);
}

#[test]
fn right_click_commands() {
    let t = tmp("errand");
    let os = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
    assert_eq!(Launch::parse(os(&[])), Ok(Launch::Window(None)));
    assert_eq!(Launch::parse(os(&["--add-zip", "--", "/a"])), Ok(Launch::Compress(Format::Zip, vec!["/a".into()])));
    assert!(Launch::parse(os(&["--add"])).is_err() && Launch::parse(os(&["--nope", "/a"])).is_err());

    // packing a folder asks nothing, replaces nothing, and closes
    let docs = t.0.join("src/docs");
    for name in ["docs.7z", "docs (2).7z"] {
        let h = launched(Launch::Compress(Format::SevenZ, vec![docs.clone()]));
        assert!(h.state().quit, "{}", h.state().status);
        assert!(t.0.join("src").join(name).is_file());
    }
    let arc = t.0.join("src/docs.7z");
    let mut h = launched(Launch::Extract { archives: vec![arc.clone()], own_folder: false });
    wait(&mut h);
    assert!(h.state().quit, "{}", h.state().status);
    // the folder was already there: the files land beside the old ones
    assert!(t.0.join("src/docs/readme_1.txt").is_file());
    let mut h = launched(Launch::Extract { archives: vec![arc.clone(), t.0.join("src/docs (2).7z")], own_folder: true });
    for _ in 0..50 {
        wait(&mut h);
        if h.state().quit { break; }
    }
    assert!(h.state().quit, "{}", h.state().status);
    assert!(t.0.join("src/docs (2)/docs/readme.txt").is_file());

    // a split archive is unpacked beside its parts, not beside the joined copy
    fs::create_dir(t.0.join("parts")).unwrap();
    let whole = t.0.join("parts/a.7z");
    fs::copy(&arc, &whole).unwrap();
    assert!(crate::place::split_volumes(&whole, 100).unwrap() > 1);
    let mut h = launched(Launch::Extract { archives: vec![t.0.join("parts/a.7z.001")], own_folder: false });
    wait(&mut h);
    assert!(t.0.join("parts/docs/readme.txt").is_file(), "{}", h.state().status);
    assert!(Path::new(&h.state().extract_to).starts_with(t.0.join("parts")));

    // "Add to archive..." suggests a name, and Cancel ends the program
    let mut h = launched(Launch::Add(vec![t.0.join("src/notes.md")]));
    assert_eq!(h.state().c_dest, t.0.join("src/notes.7z").display().to_string());
    assert!(!h.state().quit);
    click(&mut h, "Cancel");
    assert!(h.state().quit);
}

#[test]
fn every_text_is_translated() {
    let sources = [include_str!("view.rs"), include_str!("dialogs.rs"), include_str!("create.rs"), include_str!("mod.rs")];
    for source in sources {
        // tr("...") and trf("..."
        for part in source.split("tr(\"").skip(1).chain(source.split("trf(\"").skip(1)) {
            let mut end = 0;
            let bytes = part.as_bytes();
            while bytes[end] != b'"' { end += if bytes[end] == b'\\' { 2 } else { 1 }; }
            let key = part[..end].replace("\\n", "\n");
            assert!(strings::TABLE.iter().any(|row| row[0] == key), "no translations for {key:?}");
        }
    }
    for row in strings::TABLE {
        let holes = row[0].matches("{}").count();
        assert!(row.iter().all(|t| !t.is_empty() && t.matches("{}").count() == holes), "{row:?}");
    }
    for label in ["Open", "New", "Add", "Extract", "Test", "Delete"] {
        assert!(strings::TABLE.iter().any(|row| row[0] == label));
    }
}

#[test]
fn language_follows_the_desktop_then_the_system() {
    let pick = |env: &[(&str, &str)], files: &[(&str, &str)]| {
        let get = |list: &[(&str, &str)], k: &str| list.iter().find(|x| x.0 == k).map(|x| x.1.to_string());
        i18n::detect(|k| get(env, k), |p| get(files, p))
    };
    assert_eq!(pick(&[("LANG", "pt_BR.UTF-8")], &[]), Lang::Pt);
    assert_eq!(pick(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", "nb_NO:en")], &[]), Lang::Nb);
    assert_eq!(pick(&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "de:fr:en")], &[]), Lang::Fr);
    assert_eq!(pick(&[("LANG", "C"), ("LANGUAGE", "ru")], &[]), Lang::En);
    assert_eq!(pick(&[("LC_ALL", "ja_JP.UTF-8"), ("LANG", "es_ES")], &[]), Lang::Ja);
    assert_eq!(pick(&[], &[("/etc/locale.conf", "LANG=\"ko_KR.UTF-8\"\n")]), Lang::Ko);
    assert_eq!(pick(&[("HOME", "/h"), ("LANG", "en_US"), ("XDG_CURRENT_DESKTOP", "KDE")],
        &[("/h/.config/plasma-localerc", "[Translations]\nLANGUAGE=zh_CN:en_US\n")]), Lang::Zh);
    assert_eq!(pick(&[("LANG", "xx_YY")], &[]), Lang::En);
}

/// Every window in every language: no text the fonts cannot draw, and pictures to look over.
#[test]
fn every_language_can_be_drawn() {
    let t = tmp("lang");
    let arc = make(&t, "a.zip", "");
    let mut h = harness(Some(arc));
    let ctx = h.ctx.clone();
    for l in Lang::ALL {
        i18n::set(l);
        h.state_mut().language = Some(l);
        theme::install(&ctx);
        for d in [Dialog::None, Dialog::Settings, Dialog::Create, Dialog::Extract, Dialog::Bench] {
            h.state_mut().dialog = d.clone();
            h.step();
            h.step();
            h.step();
            let name = format!("{d:?}").to_lowercase();
            shot(&mut h, &format!("lang-{}-{name}", l.code()));
        }
    }
    // choosing in Settings applies at once
    h.state_mut().dialog = Dialog::Settings;
    h.step();
    h.step();
    click(&mut h, "Português");
    assert_eq!(h.state().language, Some(Lang::Pt));
    assert_eq!(i18n::lang(), Lang::Pt);
}

#[test]
fn every_choice_in_settings_applies() {
    let t = tmp("settings");
    let arc = make(&t, "a.zip", "");
    let mut h = harness(Some(arc));
    h.state_mut().dialog = Dialog::Settings;
    h.step();
    h.step();
    for l in Lang::ALL.into_iter().chain([Lang::En]) {
        click(&mut h, l.name());
        assert_eq!((h.state().language, i18n::lang()), (Some(l), l), "{}", l.name());
        h.step();
        assert!(h.query_by_label(i18n::tr("File")).is_some(), "menu bar in {}", l.name());
        assert_eq!(h.state().status, i18n::tr("Ready"));
        assert_eq!(h.state().dialog, Dialog::Settings, "stays open");
    }
    click(&mut h, "Русский");
    let auto = i18n::trf("Automatic ({})", &[&i18n::detected().name()]);
    click(&mut h, &auto);
    assert_eq!((h.state().language, i18n::lang()), (None, i18n::detected()));
    let close = i18n::tr("Close");
    click(&mut h, close);
    assert_eq!(h.state().dialog, Dialog::None);
}

#[test]
fn the_chosen_language_is_still_there_next_time() {
    let t = tmp("saved");
    assert_eq!(i18n::saved_in(&t.0), None);
    for l in Lang::ALL {
        i18n::save_in(&t.0, Some(l)).unwrap();
        assert_eq!(i18n::saved_in(&t.0), Some(l));
    }
    i18n::save_in(&t.0, None).unwrap();
    assert_eq!(i18n::saved_in(&t.0), None, "automatic");
    assert_eq!(fs::read_to_string(t.0.join("linrar/language")).unwrap(), "auto");
}

#[test]
fn screens_in_every_language() {
    if std::env::var_os("LINRAR_SHOTS").is_none() { return; }
    let t = tmp("screens");
    let arc = make(&t, "a.zip", "");
    let mut h = harness(Some(arc));
    let ctx = h.ctx.clone();
    select(&mut h, "docs");
    for l in Lang::ALL {
        i18n::set(l);
        theme::install(&ctx);
        h.state_mut().status = i18n::tr("Ready").into();
        let dialogs = [
            Dialog::About, Dialog::Message { title: i18n::tr("Cannot open").into(), text: i18n::tr("Split archives cannot be changed").into() },
            Dialog::Password { purpose: Purpose::Test }, Dialog::Hashes, Dialog::Bench, Dialog::Info("notes.md".into()), Dialog::Extract,
            Dialog::Conflicts { count: 3 }, Dialog::ConfirmDelete, Dialog::Rename { from: "notes.md".into(), to: "notes.md".into() },
            Dialog::NewFolder { name: String::new() }, Dialog::Dropped { paths: vec![t.0.join("src/notes.md")] },
            Dialog::Changed { index: 0 }, Dialog::ConfirmOpen { entry: "run.sh".into() },
        ];
        for (i, d) in dialogs.into_iter().enumerate() {
            h.state_mut().dialog = d;
            h.step();
            h.step();
            h.step();
            shot(&mut h, &format!("all-{}-{i:02}", l.code()));
        }
        h.state_mut().dialog = Dialog::None;
        h.step();
        for (i, menu) in [(14, "Edit"), (15, "Commands")] {
            click(&mut h, i18n::tr(menu));
            shot(&mut h, &format!("all-{}-{i}", l.code()));
            key(&mut h, egui::Key::Escape);
        }
        click(&mut h, i18n::tr("Extraction options"));
        shot(&mut h, &format!("all-{}-16", l.code()));
        key(&mut h, egui::Key::Escape);
        h.get_by_label("notes.md").click_secondary();
        h.step();
        h.step();
        shot(&mut h, &format!("all-{}-17", l.code()));
        key(&mut h, egui::Key::Escape);
        h.set_size(egui::vec2(1300.0, 760.0));
        h.step();
        h.step();
        shot(&mut h, &format!("all-{}-18", l.code()));
        h.set_size(egui::vec2(1474.0, 1067.0));
        select(&mut h, "docs");
    }
}

#[test]
fn help_menu_changes_the_language() {
    let mut h = harness(None);
    click(&mut h, "Help");
    h.get_by_label_contains("Language").click();
    h.step();
    h.step();
    h.step();
    shot(&mut h, "help-language");
    h.get_by_label("Français").click();
    h.step();
    wait(&mut h);
    assert_eq!((h.state().language, i18n::lang()), (Some(Lang::Fr), Lang::Fr));
    h.step();
    assert!(h.query_by_label("Fichier").is_some());
}
