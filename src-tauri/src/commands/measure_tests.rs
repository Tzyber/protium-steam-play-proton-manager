use super::*;
use crate::commands::scope::{EnvironmentSnapshot, EnvironmentState};
use crate::commands::test_util::{funktion_body, production_source};
use crate::commands::test_util::{TestDir, WireSerializer, WireValue};
use serde::ser::Serialize;
use std::path::Path;

use std::os::unix::fs as unixfs;

/// Belegter Platz einer Datei auf dem Datenträger. Die Messung zählt Blöcke,
/// nicht die Dateilänge; Tests dürfen deshalb keine festen Byte-Werte annehmen.
fn used_bytes(path: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).unwrap().blocks() * 512
}

#[test]
fn directory_size_serializes_exact_status_wire_shapes() {
    assert_eq!(
        DirectorySize::Measured { size_bytes: 42 }
            .serialize(WireSerializer)
            .unwrap(),
        WireValue::Object(vec![
            (
                "status".to_string(),
                WireValue::String("measured".to_string())
            ),
            ("sizeBytes".to_string(), WireValue::Number(42)),
        ])
    );
    assert_eq!(
        DirectorySize::Missing.serialize(WireSerializer).unwrap(),
        WireValue::Object(vec![(
            "status".to_string(),
            WireValue::String("missing".to_string()),
        )])
    );
    assert_eq!(
        DirectorySize::Failed {
            detail: "metadata failed".to_string(),
        }
        .serialize(WireSerializer)
        .unwrap(),
        WireValue::Object(vec![
            (
                "status".to_string(),
                WireValue::String("failed".to_string())
            ),
            (
                "detail".to_string(),
                WireValue::String("metadata failed".to_string()),
            ),
        ])
    );
    assert_eq!(
        DirectorySize::Failed {
            detail: String::new(),
        }
        .serialize(WireSerializer)
        .unwrap(),
        WireValue::Object(vec![(
            "status".to_string(),
            WireValue::String("failed".to_string()),
        )])
    );
}

#[test]
fn dir_size_skipped_symlinks() {
    let root = TestDir::new("dir", "symlink");

    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("big.bin"), vec![0u8; 5_000_000]).unwrap();

    let via = root.join("via-link");
    std::fs::create_dir_all(&via).unwrap();
    unixfs::symlink(&real, via.join("link-to-real")).unwrap();

    let res =
        measure_directory_with_hook(&via, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(())).unwrap();
    assert!(
        matches!(res, DirectorySize::Measured { size_bytes } if size_bytes < 1000),
        "symlink wurde gefolgt, dir_size={res:?} (sollte < 1000 sein)"
    );
}

/// Ein Hardlink belegt seinen Platz einmal. Ohne die Inode-Deduplizierung
/// zählt jeder zweite Name derselben Datei erneut.
#[test]
fn dir_size_zaehlt_hardlinks_einmal() {
    let root = TestDir::new("dir", "hardlink");
    let first = root.join("erst.bin");
    std::fs::write(&first, vec![0u8; 65_536]).unwrap();
    std::fs::hard_link(&first, root.join("zweit.bin")).unwrap();

    let expected = used_bytes(&first);
    let measured =
        measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(())).unwrap();
    assert_eq!(
        measured,
        DirectorySize::Measured {
            size_bytes: expected
        }
    );
}

/// Eine Sparse-Datei belegt nur ihre geschriebenen Blöcke. Mit der Dateilänge
/// wäre eine 8-MiB-Datei mit 4 KiB Inhalt als 8 MiB gemeldet worden.
#[test]
fn dir_size_zaehlt_bei_sparse_dateien_nur_belegte_bloecke() {
    let root = TestDir::new("dir", "sparse");
    let sparse = root.join("sparse.bin");
    let file = std::fs::File::create(&sparse).unwrap();
    file.set_len(8 * 1024 * 1024).unwrap();
    drop(file);

    let measured =
        measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(())).unwrap();
    let DirectorySize::Measured { size_bytes } = measured else {
        panic!("sparse-messung muss measured liefern: {measured:?}");
    };
    assert_eq!(size_bytes, used_bytes(&sparse));
    assert!(
        size_bytes < 8 * 1024 * 1024,
        "die Dateilänge darf nicht durchschlagen: {size_bytes}"
    );
}

/// Gegenprobe zur rein leeren Sparse-Datei: 4 KiB geschriebene Daten plus
/// `set_len(8 MiB)` belegen mindestens einen Block, aber weit weniger als die
/// logische Dateilänge.
#[test]
fn dir_size_zaehlt_bei_teilweise_beschriebener_sparse_datei_nur_belegte_bloecke() {
    use std::io::Write;

    let root = TestDir::new("dir", "sparse-written");
    let sparse = root.join("sparse-4k.bin");
    let mut file = std::fs::File::create(&sparse).unwrap();
    file.write_all(&vec![0xABu8; 4096]).unwrap();
    file.set_len(8 * 1024 * 1024).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let measured =
        measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(())).unwrap();
    let DirectorySize::Measured { size_bytes } = measured else {
        panic!("sparse-messung muss measured liefern: {measured:?}");
    };
    assert_eq!(size_bytes, used_bytes(&sparse));
    assert!(
        size_bytes > 0 && size_bytes < 8 * 1024 * 1024,
        "nur die geschriebenen Blöcke dürfen zählen: {size_bytes}"
    );
}

#[test]
fn dir_size_returns_failed_without_partial_sum_on_traversal_error() {
    let root = TestDir::new("dir", "traversal-error");
    let child = root.join("child");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::write(root.join("known.bin"), vec![0u8; 8192]).unwrap();

    let mut hook = |path: &Path| {
        if path == Path::new("child") {
            let _ = std::fs::remove_dir_all(&child);
        }
        Ok(())
    };
    let result = measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut hook);

    assert!(
        matches!(result, Ok(DirectorySize::Failed { .. })),
        "result: {result:?}"
    );
}

#[test]
fn dir_size_returns_failed_without_partial_sum_on_entry_error() {
    let root = TestDir::new("dir", "entry-error");
    let file = root.join("known.bin");
    std::fs::write(&file, vec![0u8; 8192]).unwrap();

    let mut hook = |path: &Path| {
        if path == Path::new("known.bin") {
            let _ = std::fs::remove_file(&file);
        }
        Ok(())
    };
    let result = measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut hook);

    assert!(
        matches!(result, Ok(DirectorySize::Failed { .. })),
        "result: {result:?}"
    );
}

#[test]
fn dir_size_returns_missing_when_root_disappears_before_measurement() {
    let root = TestDir::new("dir", "root-gone");

    let mut hook = |_path: &Path| {
        let _ = std::fs::remove_dir_all(&root);
        Ok(())
    };
    let result = measure_directory_with_hook(&root, &mut hook, &mut || {}, &mut |_| Ok(()));

    assert_eq!(result.unwrap(), DirectorySize::Missing);
}

#[test]
fn dir_size_erkennt_root_tausch_zwischen_stat_und_open() {
    let parent = TestDir::new("dir", "root-swap-bind");
    let root = parent.join("root");
    let old = parent.join("old");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("alt.bin"), vec![0u8; 100]).unwrap();

    let mut bind_hook = || {
        std::fs::rename(&root, &old).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("neu.bin"), vec![0u8; 200]).unwrap();
    };
    let result =
        measure_directory_with_hook(&root, &mut |_| Ok(()), &mut bind_hook, &mut |_| Ok(()));

    assert!(
        result.is_err(),
        "tausch zwischen stat und open muss abbrechen: {result:?}"
    );
    assert!(
        result.unwrap_err().detail.contains("changed while opening"),
        "meldung soll die bindung nennen"
    );
}

#[test]
fn dir_size_misst_nach_root_tausch_den_gebundenen_stand() {
    let parent = TestDir::new("dir", "root-swap-bound");
    let root = parent.join("root");
    let old = parent.join("old");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("alt.bin"), vec![0u8; 100]).unwrap();

    // tausch NACH der bindung (erster read-hook, relativ ""):
    // der walk läuft über den gebundenen deskriptor und misst die alten
    // inhalte, nicht den ersatzbaum.
    let mut read_hook = |path: &Path| {
        if path == Path::new("") {
            std::fs::rename(&root, &old).unwrap();
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("neu.bin"), vec![0u8; 200]).unwrap();
        }
        Ok(())
    };
    let result = measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut read_hook);

    assert_eq!(
        result.unwrap(),
        DirectorySize::Measured {
            size_bytes: used_bytes(&old.join("alt.bin"))
        }
    );
}

#[test]
fn dir_size_begrenzt_die_walk_tiefe_fail_closed() {
    // künstlich tiefer baum: über dem cap bricht der walk kontrolliert
    // ab (Failed) statt den blocking-thread-stack zu überlaufen.
    let root = TestDir::new("dir", "depth");
    let mut deep = root.to_path_buf();
    for _ in 0..(super::MAX_DIRECTORY_WALK_DEPTH + 50) {
        deep.push("d");
    }
    std::fs::create_dir_all(&deep).unwrap();

    let result = measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(()));
    assert!(
        matches!(result, Ok(DirectorySize::Failed { .. })),
        "zu tiefer baum muss fail-closed failed liefern: {result:?}"
    );
    let detail = match result.as_ref().unwrap() {
        DirectorySize::Failed { detail } => detail.as_str(),
        _ => "",
    };
    assert!(
        detail.contains("walk depth"),
        "meldung soll die tiefe nennen: {result:?}"
    );

    // flacher baum bleibt messbar (auf frischem root)
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut flat = root.join("flat");
    for _ in 0..10 {
        flat.push("d");
    }
    std::fs::create_dir_all(&flat).unwrap();
    std::fs::write(flat.join("payload"), vec![0u8; 7]).unwrap();
    let flat_result =
        measure_directory_with_hook(&root, &mut |_| Ok(()), &mut || {}, &mut |_| Ok(()));
    assert_eq!(
        flat_result.unwrap(),
        DirectorySize::Measured {
            size_bytes: used_bytes(&flat.join("payload"))
        }
    );
}

/// 6.8: der walk zählt jeden eintrag (datei, verzeichnis, symlink) und bricht
/// am cap ab. Der kleine cap ersetzt 100 000 fixture-einträge; die produktion
/// nutzt `limits::MAX_ENTRIES`.
#[test]
fn dir_size_bricht_am_eintrags_cap_ab() {
    let root = TestDir::new("dir", "entries");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("a.bin"), vec![0u8; 3]).unwrap();
    std::fs::write(root.join("b.bin"), vec![0u8; 4]).unwrap();
    std::fs::write(root.join("sub/c.bin"), vec![0u8; 5]).unwrap();
    unixfs::symlink("/etc", root.join("link")).unwrap();

    // fünf einträge: a.bin, b.bin, link, sub, sub/c.bin. Der symlink zählt
    // mit und wird nicht gemessen; jedes verzeichnis trägt keine Bytes bei.
    let expected = used_bytes(&root.join("a.bin"))
        + used_bytes(&root.join("b.bin"))
        + used_bytes(&root.join("sub/c.bin"));
    let measured = measure_directory_with_cap(&root, 5).unwrap();
    assert_eq!(
        measured,
        DirectorySize::Measured {
            size_bytes: expected
        }
    );

    let capped = measure_directory_with_cap(&root, 4).unwrap();
    let detail = match &capped {
        DirectorySize::Failed { detail } => detail.clone(),
        other => panic!("cap muss fail-closed failed liefern: {other:?}"),
    };
    assert!(detail.contains("walk entries"), "{capped:?}");
}

/// 6.8: der kleine cap der tests ist kein produktionsstand. Die produktion
/// reicht `MAX_ENTRIES` an den walk durch; ein `usize::MAX` an dieser stelle
/// macht jeden eintrags-cap wirkungslos und bricht den pin.
#[test]
fn dir_size_produktion_walkt_mit_max_entries() {
    let production = production_source(include_str!("measure.rs"));
    let body = funktion_body(production, "fn measure_directory_with_hook(");
    assert!(
        body.contains(concat!(
            "measure_directory_with_hook_cap(path, before_metadata, before_bind, ",
            "before_read, MAX_ENTRIES)"
        )),
        "{body}"
    );
}

#[test]
fn dir_size_rejects_u64_overflow_and_javascript_unsafe_sum() {
    assert!(super::checked_size_add(u64::MAX, 1).is_err());
    assert!(super::checked_size_add(MAX_SAFE_JS_INTEGER, 1).is_err());
    assert_eq!(
        super::checked_size_add(MAX_SAFE_JS_INTEGER - 1, 1).unwrap(),
        MAX_SAFE_JS_INTEGER
    );
}

#[test]
fn batch_dir_sizes_with_state_misst_unterscheidet_missing_sperrt_fremde_und_begrenzt_batch() {
    let root = TestDir::new("dir", "batch-dir-sizes");

    let library = root.join("library");
    let existing = library.join("existing");
    let missing = library.join("missing");
    let outside = root.join("outside");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(existing.join("data.bin"), [1u8; 5]).unwrap();

    let state = EnvironmentState::for_test(EnvironmentSnapshot::for_test(
        root.join("steam"),
        vec![library],
        Vec::new(),
        root.join("cache"),
        root.join("config"),
    ));

    let existing_key = existing.to_string_lossy().into_owned();
    let missing_key = missing.to_string_lossy().into_owned();
    let outside_key = outside.to_string_lossy().into_owned();

    let results = batch_dir_sizes_with_state(
        &state,
        vec![
            existing_key.clone(),
            missing_key.clone(),
            outside_key.clone(),
        ],
    )
    .unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(
        results.get(&existing_key),
        Some(&DirectorySize::Measured {
            size_bytes: used_bytes(&existing.join("data.bin"))
        })
    );
    assert_eq!(results.get(&missing_key), Some(&DirectorySize::Missing));
    match results.get(&outside_key) {
        Some(DirectorySize::Failed { detail }) => {
            assert!(
                detail == errcode::BLOCKED_LOCATION
                    || detail.starts_with(&format!("{}: ", errcode::BLOCKED_LOCATION)),
                "unerwarteter detail: {detail}"
            );
        }
        other => panic!("unauthorized path muss Failed(blocked-location) liefern: {other:?}"),
    }

    let overflow =
        batch_dir_sizes_with_state(&state, vec![existing_key; MAX_BATCH_DIR_SIZE_PATHS + 1])
            .unwrap_err();
    assert!(
        overflow.has_code(errcode::SIZE_LIMIT),
        "batch-cap muss size-limit-exceeded liefern: {overflow}"
    );
}
