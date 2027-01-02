use super::*;
use crate::pictures::{clean_up, cleaned, noted, with};

const ANA: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn two(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("agentmind-attached-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    // One has a space in its path, as many homes on Windows have.
    let (here, there) = (root.join("made up"), root.join("there"));
    for folder in [&here, &there] {
        std::fs::create_dir_all(folder).unwrap();
    }
    (root, here, there)
}

#[test]
fn a_message_takes_its_files_along_and_names_them_where_they_are() {
    let (root, here, there) = two("along");
    let plan = root.join("the plan (new).pdf");
    std::fs::write(&plan, "%PDF made up").unwrap();
    let (file, picture) =
        (keep(&here, &plan).unwrap(), pictures::keep(&here, &b"\x89PNG\r\n\x1a\nmade up"[..]).unwrap().unwrap());
    assert_eq!(shown(&file), Some("the_plan__new_.pdf"));
    let text =
        with(&format!("Look at {} and mail ana@made.up.", mention(&file)), std::slice::from_ref(&picture)) + "\n\nEnd";
    let (packed, files) = pack(&here, &text).unwrap();
    assert!(!packed.contains("made up") && crate::secrets::clean(&packed) == packed, "{packed}");
    assert!(unpack(&there, ANA, &packed).is_err(), "nothing came yet");
    for (file, copy) in &files {
        assert!(wants(&there, ANA, file).unwrap());
        take(&there, ANA, file, &std::fs::read(copy).unwrap()).unwrap();
        assert!(!wants(&there, ANA, file).unwrap(), "once is enough");
    }
    let got = unpack(&there, ANA, &packed).unwrap();
    assert!(unpack(&there, &ANA.replace('0', "f"), &packed).is_err(), "it is another sender's");
    let (at_file, at_picture) =
        (got.split(['@', ' ']).find(|word| word.ends_with(".pdf")).unwrap(), &pictures::taken(&got).1[0]);
    assert_eq!(
        (std::fs::read(at_file).unwrap(), std::fs::read(at_picture).unwrap()),
        (std::fs::read(&plan).unwrap(), std::fs::read(&picture).unwrap())
    );
    assert_eq!(copy(&there, at_picture).unwrap(), Path::new(at_picture), "an agent that takes pictures itself gets it");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(at_file).unwrap().permissions()) & 0o777,
        0o600
    );

    assert_eq!(noted(&text), "[Picture]\nLook at @the_plan__new_.pdf and mail ana@made.up.\n\nEnd");
    assert_eq!([noted(&got), crate::secrets::clean(&noted(&text)).into()], [noted(&text), noted(&text)]);
    assert_eq!(cleaned(&text), text);

    let old = std::time::SystemTime::now() - pictures::KEPT - std::time::Duration::from_secs(60);
    for path in [&file, at_file, &**at_picture] {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
    }
    clean_up(&here);
    clean_up(&there);
    assert_eq!(
        [&file, at_file, at_picture, &picture].map(|path| Path::new(path).exists()),
        [false, false, false, true]
    );
    assert!(pack(&here, &text).unwrap_err().to_string().contains("gone"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_hostile_computer_writes_only_into_its_own_folder() {
    let (root, _, there) = two("hostile");
    let id = "0123456789abcdef0123456789abcdef";
    let file = |id: &str, name: &str, size| Attached { id: id.into(), name: name.into(), size };
    for (name, kept) in [
        ("../../../evil.sh", "evil.sh"),
        (r"C:\Windows\CON", "CON"),
        ("..", "file"),
        (".bashrc", "bashrc"),
        ("a\0b\u{202e}c.txt. ", "a_b_c.txt._"),
        ("*/**", "__"),
        ("password=zebrafish1", "password__secret_removed__password_"),
    ] {
        assert_eq!(plain_name(name), kept);
        take(&there, ANA, &file(id, name, 2), b"hi").unwrap();
        assert!(theirs(&folder(&there), ANA).join(format!("agentmind-{id}-{kept}")).is_file(), "{name:?}");
    }
    let long = plain_name(&format!("{}.tar", "é".repeat(400)));
    assert!(long.chars().count() <= LONGEST + 1 && long.ends_with(".tar") && plain_name(&long) == long);
    for (id, name, size) in [
        ("../../../../../../../../evil/0123456", "a", 2),
        ("", "a", 2),
        (&id.to_uppercase(), "a", 2),
        (id, "", 2),
        (id, "short", 3),
    ] {
        assert!(take(&there, ANA, &file(id, name, size), b"hi").is_err(), "{id} {name} {size}");
    }
    assert!(take(&there, "../..", &file(id, "a", 2), b"hi").is_err());
    assert_eq!(
        [file(id, "", LARGEST + 1), file(id, "a", LARGEST_FILE + 1), file(id, "b", LARGEST_FILE)]
            .map(|file| wants(&there, ANA, &file).is_ok()),
        [false, false, true]
    );
    assert_eq!(std::fs::read_dir(&there).unwrap().count(), 1, "nothing beside the folder for files");
    for text in [format!("{LINE}{MARK}{id}"), format!("@{MARK}{id}-other.txt")] {
        assert!(unpack(&there, ANA, &text).is_err(), "{text}");
    }
    let odd = format!("@{MARK}{id}-../../a.txt");
    assert_eq!(unpack(&there, ANA, &odd).unwrap(), odd, "that is no mark");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn only_pictures_leave_as_pictures() {
    let png = b"\x89PNG\r\n\x1a\nmade up".to_vec();
    let given = sendable(vec![
        Picture::Bytes(png.clone()),
        Picture::Bytes(b"secret words".to_vec()),
        Picture::Gone,
        Picture::File("/made/up".into()),
    ]);
    assert_eq!(given, [Some(png), None, None, None]);
}

#[test]
fn a_pasted_text_is_a_line_with_its_first_words_and_is_found_again_without_its_path() {
    let (root, here, there) = two("pasted");
    let long = format!("<html lang=\"en\">\n  <p>@\"made up\" (really)</p>\n{}", "a word ".repeat(2000));
    let one = keep_paste(&here, &long).unwrap();
    assert!(
        one.first.starts_with("<html lang=\"en\"> <p>@\"made up\" (really)</p> a word") && one.first.ends_with('…')
    );
    let secret = keep_paste(&here, &format!("ANTHROPIC_API_KEY=sk-ant-api03-{}", "a1B2".repeat(20))).unwrap();
    assert!(!secret.first.contains("a1B2"), "{secret:?}");

    let text = with_pastes("What is this?", &[one.clone(), secret.clone()]);
    assert_eq!(pastes(&text), ("What is this?".into(), vec![one.clone(), secret]));
    assert_eq!(pastes(&with_pastes("", std::slice::from_ref(&one))), (String::new(), vec![one.clone()]));
    let text = with_pastes("What is this?", std::slice::from_ref(&one));
    let graph = crate::secrets::clean(&noted(&text)).to_string();
    assert!(!graph.contains("made up/") && !graph.contains(root.to_str().unwrap()), "{graph}");
    assert_eq!(brief(&graph), format!("What is this?\n\nPasted text ({})", one.first));
    assert_eq!(placed(&here, &graph), text, "it can be sent once more");
    assert_eq!(placed(&here, &text), text);
    let (words, named) = pastes(&graph);
    assert_eq!((words.as_str(), pasted(&here, &named[0].path, 1 << 20).unwrap()), ("What is this?", long.clone()));

    let (packed, files) = pack(&here, &text).unwrap();
    assert_eq!(files.len(), 1);
    take(&there, ANA, &files[0].0, long.as_bytes()).unwrap();
    let got = unpack(&there, ANA, &packed).unwrap();
    assert!(Path::new(&pastes(&got).1[0].path).is_file(), "{got}");
    assert_eq!(pasted(&there, &pastes(&noted(&got)).1[0].path, 5).unwrap(), "<html");
    assert!(pasted(&here, "/etc/hosts", 5).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
