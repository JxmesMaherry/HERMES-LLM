use super::*;
use crate::{
    archive::{ArchiveIndex, MemoryDraft},
    conversation_import::Provider,
};
use serde_json::{json, Value};
use std::process::Command;
use tokio_util::sync::CancellationToken;

#[test]
fn backup_requires_a_separate_volume_and_validates_the_tree() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("Source");
    fs::create_dir(&source).unwrap();
    let repository = fixture.path().join("Backup");
    assert!(repository_path(&repository, &source, true).is_err());
    assert!(!repository.exists());
    std::os::unix::fs::symlink(&repository, source.join("Link")).unwrap();
    assert!(check_tree(&source).is_err());
}

#[test]
fn backup_launch_agent_checks_hourly_at_and_after_login() {
    let xml = launch_plist(Path::new(
        "/Applications/Anamnesis.app/Contents/MacOS/anamnesis",
    ))
    .unwrap();
    let plist: plist::Value = plist::from_bytes(&xml).unwrap();
    let job = plist.as_dictionary().unwrap();
    assert_eq!(job["Label"].as_string(), Some(LABEL));
    assert_eq!(job["RunAtLoad"].as_boolean(), Some(true));
    assert_eq!(
        job["StartInterval"].as_unsigned_integer(),
        Some(u64::from(CHECK_INTERVAL))
    );
    assert_eq!(
        job["ProgramArguments"].as_array().unwrap()[1].as_string(),
        Some("--backup-run")
    );
}

#[test]
#[ignore = "Requires Restic and temporary test volumes. See docs/BACKUPS.md."]
fn restores_verified_archive_to_a_fresh_mac_profile() {
    let executable = PathBuf::from(env::var_os("HERMES_TEST_RESTIC").expect("Restic binary"));
    let backup_volume =
        PathBuf::from(env::var_os("HERMES_TEST_BACKUP_VOLUME").expect("backup test volume"));
    let recovery_volume =
        PathBuf::from(env::var_os("HERMES_TEST_RECOVERY_VOLUME").expect("recovery test volume"));
    let fixture = tempfile::tempdir().unwrap();
    let backup_fixture = tempfile::tempdir_in(backup_volume).unwrap();
    let fresh_mac = tempfile::tempdir_in(recovery_volume).unwrap();
    let old_profile = fixture.path().join("Original app data");
    let source = fixture.path().join("Original SSD");
    let fresh_profile = fresh_mac.path().join("Fresh app data");
    let destination = fresh_mac.path().join("Replacement SSD");
    for directory in [&old_profile, &source, &destination] {
        fs::create_dir(directory).unwrap();
    }
    let original = Location::select(&source, fixture.path(), &old_profile, true).unwrap();
    original.save(&old_profile).unwrap();

    let report = fixture.path().join("synthetic-docket.md");
    let pdf = fixture.path().join("scanned-hearing.pdf");
    let pdf_bytes = include_bytes!("../../../../../tests/fixtures/scanned-hearing.pdf");
    let private = "Private fixture Anamnesis-RECOVERY-CANARY-7331";
    fs::write(&report, private).unwrap();
    fs::write(&pdf, pdf_bytes).unwrap();
    original.import(&[report, pdf]).unwrap();
    for (provider, name, fixture_json) in [
        (
            Provider::Chatgpt,
            "chatgpt.json",
            include_str!("../../../../../tests/fixtures/conversations/chatgpt.json"),
        ),
        (
            Provider::Claude,
            "claude.json",
            include_str!("../../../../../tests/fixtures/conversations/claude.json"),
        ),
    ] {
        let export = fixture.path().join(name);
        fs::write(&export, fixture_json).unwrap();
        original.import_conversations(provider, &[export]).unwrap();
    }
    let chats = serde_json::to_value(original.conversations(0).unwrap()).unwrap();
    assert_eq!(chats["total"], 2);
    let conversation_id = chats["entries"][0]["id"].as_str().unwrap();
    let memory = original
        .save_memory(MemoryDraft::Create {
            title: "First revision".into(),
            text: "Original strategy for the synthetic archive.".into(),
            source_id: Some(conversation_id.into()),
        })
        .unwrap();
    original
        .approve_passage(
            original.id(),
            "Approved excerpt".into(),
            "Public fixture hearing date.".into(),
        )
        .unwrap();
    let suggestion_id = Uuid::new_v4();
    let inbox_file = source
        .join("Anamnesis/Approved/Inbox")
        .join(format!("{suggestion_id}.json"));
    fs::write(&inbox_file, json!({
        "version":1, "id":suggestion_id, "title":"Still in review", "text":"An unapproved proposal",
        "submitted_by":"Claude", "submitted_at":sync::now(), "approved_source_ids":[]
    }).to_string()).unwrap();

    let key_id = Uuid::new_v4();
    let key = key_path(&old_profile, key_id);
    let offline_key = fresh_mac.path().join("recovery.key");
    let test_key = format!("{}\n", "a".repeat(64));
    atomic_write(&key, test_key.as_bytes()).unwrap();
    let repository = repository_path(
        &backup_fixture.path().join("Encrypted repository"),
        &source,
        true,
    )
    .unwrap();
    let restic = Restic::new(&executable, &repository, &key);
    restic.initialize().unwrap();
    assert!(restic.completed_snapshots(None, true).unwrap().is_empty());
    let settings = Settings {
        repository: repository.clone(),
        repository_id: restic.repository_id().unwrap(),
        archive_id: original.id(),
        key_id,
        executable: executable.clone(),
    };
    let first = run(&old_profile, &settings, false).unwrap().unwrap();
    atomic_write(
        &old_profile.join(SETTINGS),
        &serde_json::to_vec(&settings).unwrap(),
    )
    .unwrap();
    export_recovery_key(&old_profile, &offline_key).unwrap();
    assert!(export_recovery_key(&old_profile, &offline_key).is_err());
    assert!(export_recovery_key(&old_profile, &repository.join("key")).is_err());
    assert_eq!(fs::read(&offline_key).unwrap(), test_key.as_bytes());
    assert!(run(&old_profile, &settings, true).unwrap().is_none());
    original
        .save_memory(MemoryDraft::Edit {
            id: memory,
            expected_revision: 1,
            title: "Second revision".into(),
            text: "Updated strategy for the synthetic archive.".into(),
        })
        .unwrap();
    let second = run(&old_profile, &settings, false).unwrap().unwrap();
    assert_ne!(first, second);

    // A snapshot exists but never received the successful-run tag.
    let pending = Command::new(&executable)
        .args(["--no-cache", "--repo"])
        .arg(&repository)
        .arg("--password-file")
        .arg(&key)
        .current_dir(source.join("Anamnesis"))
        .args([
            "backup",
            "--json",
            "--quiet",
            "--tag",
            "hermes-pending",
            ".",
        ])
        .output()
        .unwrap();
    assert!(pending.status.success());
    let pending: Value = serde_json::from_slice(&pending.stdout).unwrap();
    assert!(restic
        .completed_snapshots(pending["snapshot_id"].as_str(), false)
        .unwrap()
        .is_empty());
    assert_eq!(restic.completed_snapshots(None, false).unwrap().len(), 2);
    let swapped = backup_fixture.path().join("Disconnected repository");
    fs::rename(&repository, &swapped).unwrap();
    assert!(run(&old_profile, &settings, false).is_err());
    let report = Report::for_settings(&old_profile, &settings).unwrap();
    assert_eq!(report.last_snapshot.as_deref(), Some(second.as_str()));
    assert!(report.error.is_some());
    assert!(!repository.exists());
    fs::rename(swapped, &repository).unwrap();

    for entry in WalkDir::new(&repository) {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            assert!(!fs::read(entry.path())
                .unwrap()
                .windows(private.len())
                .any(|part| part == private.as_bytes()));
        }
    }
    let unplugged = fixture.path().join("Disconnected SSD");
    fs::rename(&source, unplugged).unwrap();
    fs::rename(
        &old_profile,
        fixture.path().join("Unavailable original profile"),
    )
    .unwrap();
    assert!(original.verify().is_err());

    let recovery = Restic::new(&executable, &repository, &offline_key);
    let wrong_key = fresh_mac.path().join("wrong.key");
    atomic_write(&wrong_key, "b".repeat(64).as_bytes()).unwrap();
    let wrong = Restic::new(&executable, &repository, &wrong_key);
    assert!(restore(&wrong, &fresh_profile, &destination, None).is_err());
    assert!(destination.read_dir().unwrap().next().is_none());

    let preexisting = destination.join("Anamnesis");
    fs::create_dir(&preexisting).unwrap();
    fs::write(preexisting.join("keep.txt"), "Unrelated existing data").unwrap();
    let (recovered, checked) = restore(&recovery, &fresh_profile, &destination, None).unwrap();
    assert!(checked >= 5);
    assert!(!fresh_profile.exists());
    assert!(preexisting.join("keep.txt").is_file());

    fs::create_dir(&fresh_profile).unwrap();
    let restored = Location::select(&recovered, fresh_mac.path(), &fresh_profile, false).unwrap();
    restored.save(&fresh_profile).unwrap();
    assert_eq!(restored.id(), original.id());
    assert_eq!(Location::load(&fresh_profile).unwrap().unwrap(), restored);
    assert_eq!(
        serde_json::to_value(restored.conversations(0).unwrap()).unwrap(),
        chats
    );
    let restored_memory = serde_json::to_value(restored.memory(memory).unwrap()).unwrap();
    assert_eq!(restored_memory["source"]["snapshot_id"], conversation_id);
    assert_eq!(restored_memory["revisions"][1]["title"], "Second revision");
    let sharing = serde_json::to_value(restored.sharing(restored.id()).unwrap()).unwrap();
    assert_eq!(sharing["approved"][0]["title"], "Approved excerpt");
    assert_eq!(sharing["suggestions"][0]["title"], "Still in review");
    let restored_pdf = WalkDir::new(recovered.join("Originals"))
        .into_iter()
        .map(|entry| entry.unwrap())
        .find(|entry| entry.file_name() == "scanned-hearing.pdf")
        .unwrap();
    assert_eq!(fs::read(restored_pdf.path()).unwrap(), pdf_bytes);
    let mut index = ArchiveIndex::default();
    let answer = index
        .search_with(
            &restored,
            "Anamnesis RECOVERY CANARY 7331",
            &CancellationToken::new(),
            None,
        )
        .unwrap();
    let citation = answer
        .citations
        .iter()
        .find(|item| item.title == "synthetic-docket.md")
        .unwrap();
    assert_eq!(restored.source(&citation.source).unwrap().text, private);
    assert_eq!(
        fs::read_to_string(restored.original_path(&citation.source).unwrap()).unwrap(),
        private
    );

    let (earlier, _) = restore(&recovery, &fresh_profile, &destination, Some(&first[..8])).unwrap();
    let earlier = Location::select(&earlier, fresh_mac.path(), &fresh_profile, false).unwrap();
    let note = serde_json::to_value(earlier.memory(memory).unwrap()).unwrap();
    assert_eq!(note["revisions"].as_array().map(Vec::<Value>::len), Some(1));
}
