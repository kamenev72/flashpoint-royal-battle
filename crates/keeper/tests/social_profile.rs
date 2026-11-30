use flashpoint_keeper::{
    indexer::store::{IndexBatch, IndexBinding},
    social::profile::{ProfileConsent, XEvidenceClass, XLinkObservation, XObservationMethod},
    store::{encode_u64, Store},
};
use rusqlite::{params, Connection};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "fp004-social-profile-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn db(&self) -> PathBuf {
        self.0.join("keeper.sqlite")
    }
    fn store(&self) -> Store {
        let mut store = Store::open(self.db()).unwrap();
        store.migrate_social().unwrap();
        store
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn observation(id: &str, handle: &str) -> XLinkObservation {
    XLinkObservation {
        x_id: id.to_owned(),
        handle: handle.to_owned(),
        observed_at: u64::MAX,
        method: XObservationMethod::OAuth2PkceS256,
        evidence: XEvidenceClass::Simulated,
    }
}
fn opt_in() -> ProfileConsent {
    ProfileConsent {
        reveal_open_positions: true,
        x_public_link: true,
    }
}
fn binding() -> IndexBinding {
    IndexBinding {
        genesis: [8; 32],
        program: [2; 32],
        abi_digest: [4; 32],
        manifest_digest: [5; 32],
    }
}

fn profile_key(wallet: [u8; 32]) -> String {
    format!("social_profile/{}", bs58::encode(wallet).into_string())
}
fn profile_fixture(wallet: [u8; 32], version: u64) -> Vec<u8> {
    let mut bytes = b"SP1\0".to_vec();
    bytes.extend_from_slice(&wallet);
    bytes.extend_from_slice(&version.to_be_bytes());
    bytes.extend_from_slice(&[0, 0, 0]); // consent flags, empty display, no X observation.
    bytes
}
fn replace_profile(scratch: &Scratch, wallet: [u8; 32], bytes: &[u8]) {
    let conn = Connection::open(scratch.db()).unwrap();
    conn.execute(
        "UPDATE meta SET value=?1 WHERE key=?2",
        params![bytes, profile_key(wallet)],
    )
    .unwrap();
}

#[test]
fn opening_does_not_migrate_or_admit_unversioned_profile_operations() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.social_profile([1; 32]).is_err());
    assert!(store.create_social_profile([1; 32]).is_err());
    assert!(store
        .update_social_profile([1; 32], 0, Some("Alice"))
        .is_err());
    assert!(store.update_social_consent([1; 32], 0, opt_in()).is_err());
    assert!(store
        .link_social_x([1; 32], 0, observation("42", "alice"))
        .is_err());
    assert!(store.unlink_social_x([1; 32], 0).is_err());
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM meta WHERE key GLOB 'social_profile*'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(conn);
    let mut store = Store::open(scratch.db()).unwrap();
    store.migrate_social().unwrap();
    assert!(store.social_profile([1; 32]).unwrap().is_none());
}

#[test]
fn openpositions_default_off() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    assert!(store.social_profile([1; 32]).unwrap().is_none());
    let profile = store.create_social_profile([1; 32]).unwrap();
    assert_eq!(profile.wallet, [1; 32]);
    assert_eq!(profile.version, 0);
    assert_eq!(profile.display_name, None);
    assert!(!profile.consent.reveal_open_positions);
    assert!(!profile.consent.x_public_link);
    assert_eq!(profile.public().wallet, [1; 32]);
    assert_eq!(profile.public().version, 0);
    assert!(!profile.consent.reveal_open_positions);
    assert!(profile.public().x_link.is_none());
    assert!(store.create_social_profile([1; 32]).is_err());
}

#[test]
fn profile_updates_are_wallet_scoped_and_cas_checked() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.create_social_profile([2; 32]).unwrap();
    let first = store
        .update_social_profile([1; 32], 0, Some("Trader_1"))
        .unwrap();
    assert_eq!(first.version, 1);
    assert_eq!(first.public().display_name.as_deref(), Some("Trader_1"));
    assert!(store
        .update_social_profile([1; 32], 0, Some("Stale"))
        .is_err());
    assert_eq!(store.social_profile([1; 32]).unwrap(), Some(first));
    assert_eq!(
        store.social_profile([2; 32]).unwrap().unwrap().display_name,
        None
    );
    assert!(store.update_social_profile([3; 32], 0, None).is_err());
}

#[test]
fn display_metadata_is_utf8_bounded_and_rejects_controls_or_ambiguous_whitespace() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    let original = store.create_social_profile([1; 32]).unwrap();
    let long = "A".repeat(65);
    for value in [
        "",
        " leading",
        "trailing ",
        "A\nB",
        "A\u{0}B",
        "\u{a0}Alice",
        "Alice\u{a0}",
        long.as_str(),
    ] {
        assert!(store
            .update_social_profile([1; 32], 0, Some(value))
            .is_err());
        assert_eq!(
            store.social_profile([1; 32]).unwrap(),
            Some(original.clone())
        );
    }
    for (version, value) in [
        "🦀".repeat(16),
        "<img src=x>".to_owned(),
        "https://x.test".to_owned(),
        "Иван".to_owned(),
    ]
    .into_iter()
    .enumerate()
    {
        let profile = store
            .update_social_profile([1; 32], version as u64, Some(&value))
            .unwrap();
        assert_eq!(profile.display_name, Some(value));
    }
    assert_eq!(
        store
            .update_social_profile([1; 32], 4, None)
            .unwrap()
            .display_name,
        None
    );
}

#[test]
fn link_requires_express_consent_and_uses_one_profile_version() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    assert!(store
        .link_social_x([1; 32], 0, observation("18446744073709551615", "alice"))
        .is_err());
    let consent = store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    assert_eq!(consent.version, 1);
    assert!(store
        .link_social_x([1; 32], 0, observation("18446744073709551615", "alice"))
        .is_err());
    let linked = store
        .link_social_x([1; 32], 1, observation("18446744073709551615", "alice"))
        .unwrap();
    assert_eq!(linked.version, 2);
    assert_eq!(linked.public().x_link.unwrap().x_id, "18446744073709551615");
    assert!(store.update_social_consent([1; 32], 1, opt_in()).is_err());
}

#[test]
fn wallet_links_no_money_merge() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.migrate_index(&binding()).unwrap();
    let index = store.index_snapshot().unwrap();
    for wallet in [[1; 32], [2; 32]] {
        store.create_social_profile(wallet).unwrap();
        store.update_social_consent(wallet, 0, opt_in()).unwrap();
        store
            .link_social_x(wallet, 1, observation("1234567890123456789", "alice"))
            .unwrap();
    }
    store.unlink_social_x([1; 32], 2).unwrap();
    assert!(store
        .social_profile([1; 32])
        .unwrap()
        .unwrap()
        .x_link
        .is_none());
    assert_eq!(
        store
            .social_profile([2; 32])
            .unwrap()
            .unwrap()
            .x_link
            .unwrap()
            .x_id,
        "1234567890123456789"
    );
    assert_eq!(store.index_snapshot().unwrap(), index);
}

#[test]
fn unlink_is_local_durable_and_invalidates_old_callbacks_even_without_link() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    store
        .link_social_x([1; 32], 1, observation("42", "alice"))
        .unwrap();
    let unlinked = store.unlink_social_x([1; 32], 2).unwrap();
    assert_eq!(unlinked.version, 3);
    assert!(!unlinked.consent.x_public_link);
    assert!(unlinked.consent.reveal_open_positions);
    assert!(unlinked.public().x_link.is_none());
    assert!(store
        .link_social_x([1; 32], 2, observation("42", "alice"))
        .is_err());
    let again = store.unlink_social_x([1; 32], 3).unwrap();
    assert_eq!(again.version, 4);
    drop(store);
    let store = Store::open(scratch.db()).unwrap();
    assert_eq!(store.social_profile([1; 32]).unwrap(), Some(again));
}

#[test]
fn consent_revocation_removes_public_identity_and_stale_share_version() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    store
        .link_social_x([1; 32], 1, observation("42", "alice"))
        .unwrap();
    let revoked = store
        .update_social_consent([1; 32], 2, ProfileConsent::default())
        .unwrap();
    assert_eq!(revoked.version, 3);
    assert!(!revoked.consent.reveal_open_positions);
    assert!(revoked.x_link.is_none());
    assert!(store
        .link_social_x([1; 32], 2, observation("42", "alice"))
        .is_err());
    let renewed = store.update_social_consent([1; 32], 3, opt_in()).unwrap();
    assert!(renewed.public().x_link.is_none());
}

#[test]
fn same_handle_new_id_new_identity() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    store
        .link_social_x([1; 32], 1, observation("42", "alice"))
        .unwrap();
    let changed = store
        .link_social_x([1; 32], 2, observation("43", "alice"))
        .unwrap();
    assert_eq!(changed.version, 3);
    assert_eq!(changed.x_link.unwrap().x_id, "43");
}

#[test]
fn x_id_and_handle_are_canonical_and_bounded() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    let consent = store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    for id in [
        "",
        "0",
        "01",
        "+1",
        "1.0",
        "1e3",
        " 42",
        "18446744073709551616",
    ] {
        assert!(store
            .link_social_x([1; 32], 1, observation(id, "alice"))
            .is_err());
    }
    for handle in [
        "",
        "@alice",
        "alice<script>",
        "alice smith",
        "abcdefghijklmnop",
        "álîce",
    ] {
        assert!(store
            .link_social_x([1; 32], 1, observation("42", handle))
            .is_err());
    }
    assert_eq!(store.social_profile([1; 32]).unwrap(), Some(consent));
}

#[test]
fn synthetic_proof_not_live() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    let linked = store
        .link_social_x([1; 32], 1, observation("42", "alice"))
        .unwrap();
    let public = linked.public().x_link.unwrap();
    assert_eq!(public.evidence, XEvidenceClass::Simulated);
    assert_eq!(public.method, XObservationMethod::OAuth2PkceS256);
    assert_eq!(public.observed_at, u64::MAX);
    drop(store);
    let store = Store::open(scratch.db()).unwrap();
    assert_eq!(
        store
            .social_profile([1; 32])
            .unwrap()
            .unwrap()
            .public()
            .x_link,
        Some(public)
    );
}

#[test]
fn version_crosses_signed_limit_and_rejects_rollover_atomically() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    drop(store);
    replace_profile(&scratch, [1; 32], &profile_fixture([1; 32], u64::MAX - 1));
    let mut store = Store::open(scratch.db()).unwrap();
    let last = store.unlink_social_x([1; 32], u64::MAX - 1).unwrap();
    assert_eq!(last.version, u64::MAX);
    assert!(store.unlink_social_x([1; 32], u64::MAX).is_err());
    assert!(store
        .update_social_profile([1; 32], u64::MAX, Some("Overflow"))
        .is_err());
    assert_eq!(store.social_profile([1; 32]).unwrap(), Some(last.clone()));
    drop(store);
    let store = Store::open(scratch.db()).unwrap();
    assert_eq!(store.social_profile([1; 32]).unwrap(), Some(last));
}

#[test]
fn additive_social_migration_preserves_index_tracking_and_native_chain_binding() {
    let scratch = Scratch::new();
    let mut store = Store::open(scratch.db()).unwrap();
    store.migrate_index(&binding()).unwrap();
    store
        .commit_index_batch(
            &binding(),
            &IndexBatch {
                watermark: 11,
                cursor: vec![5, 6],
                ..Default::default()
            },
        )
        .unwrap();
    let before = store.index_snapshot().unwrap();
    drop(store);
    let mut store = Store::open(scratch.db()).unwrap();
    store.migrate_social().unwrap();
    store.migrate_social().unwrap();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(
        store.chain_binding().unwrap(),
        Some((binding().genesis, binding().program))
    );
    drop(store);
    let store = Store::open(scratch.db()).unwrap();
    assert_eq!(store.index_snapshot().unwrap(), before);
    assert_eq!(store.social_profile([1; 32]).unwrap().unwrap().version, 1);
}

#[test]
fn strict_profile_envelope_refuses_unknown_truncated_trailing_and_wrong_wallet_data() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    drop(store);
    let original = profile_fixture([1; 32], 0);
    let mut wrong_version = original.clone();
    wrong_version[2] = b'2';
    let mut invalid_flags = original.clone();
    invalid_flags[44] = 4;
    let mut invalid_link_tag = original.clone();
    invalid_link_tag[46] = 2;
    let mut trailing = original.clone();
    trailing.push(0);
    let mut linked = original[..44].to_vec();
    linked.extend_from_slice(&[2, 0, 1, 2, b'4', b'2', 5, b'a', b'l', b'i', b'c', b'e']);
    linked.extend_from_slice(&[255; 8]);
    linked.extend_from_slice(&[1, 0]);
    let mut unknown_method = linked.clone();
    let method_offset = unknown_method.len() - 2;
    unknown_method[method_offset] = 2;
    let mut unknown_evidence = linked.clone();
    let evidence_offset = unknown_evidence.len() - 1;
    unknown_evidence[evidence_offset] = 2;
    let mut no_consent = linked;
    no_consent[44] = 0;
    let mut invalid_utf8 = original[..44].to_vec();
    invalid_utf8.extend_from_slice(&[0, 1, 255, 0]);
    let mut oversized_display = original[..44].to_vec();
    oversized_display.extend_from_slice(&[0, 65]);
    oversized_display.extend_from_slice(&[b'A'; 65]);
    oversized_display.push(0);
    let mut control_display = original[..44].to_vec();
    control_display.extend_from_slice(&[0, 3, b'A', b'\n', b'B', 0]);
    let mut noncanonical_id = unknown_method.clone();
    noncanonical_id[method_offset] = 1;
    noncanonical_id[48] = b'0';
    let mut malformed_handle = noncanonical_id.clone();
    malformed_handle[48] = b'4';
    malformed_handle[51] = b'@';
    for bytes in [
        vec![],
        original[..40].to_vec(),
        profile_fixture([2; 32], 0),
        wrong_version,
        invalid_flags,
        invalid_link_tag,
        trailing,
        unknown_method,
        unknown_evidence,
        no_consent,
        invalid_utf8,
        oversized_display,
        control_display,
        noncanonical_id,
        malformed_handle,
        vec![0; 16 * 1024 + 1],
    ] {
        replace_profile(&scratch, [1; 32], &bytes);
        let mut store = Store::open(scratch.db()).unwrap();
        assert!(store.social_profile([1; 32]).is_err());
        assert!(store.migrate_social().is_err());
    }
}

#[test]
fn migration_refuses_noncanonical_record_keys_without_duplicate_wallet_alias() {
    let scratch = Scratch::new();
    let store = scratch.store();
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    conn.execute(
        "INSERT INTO meta(key,value) VALUES('social_profile/invalid0alias',?1)",
        params![profile_fixture([1; 32], 0)],
    )
    .unwrap();
    drop(conn);
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.migrate_social().is_err());
}

#[test]
fn migration_refuses_unversioned_records_and_unknown_namespace_version() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    conn.execute(
        "DELETE FROM meta WHERE key='social_profile_namespace_version'",
        [],
    )
    .unwrap();
    drop(conn);
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.migrate_social().is_err());
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    conn.execute(
        "INSERT INTO meta(key,value) VALUES('social_profile_namespace_version',?1)",
        params![encode_u64(2).as_slice()],
    )
    .unwrap();
    drop(conn);
    let mut store = Store::open(scratch.db()).unwrap();
    assert!(store.migrate_social().is_err());
    assert!(store.social_profile([1; 32]).is_err());
}

#[test]
fn stored_social_records_are_bounded_typed_and_have_no_credential_fields() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    store.update_social_consent([1; 32], 0, opt_in()).unwrap();
    store
        .link_social_x([1; 32], 1, observation("42", "alice"))
        .unwrap();
    drop(store);
    let conn = Connection::open(scratch.db()).unwrap();
    let mut query = conn
        .prepare("SELECT key,value FROM meta WHERE key GLOB 'social_profile*' ORDER BY key")
        .unwrap();
    let rows = query
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|(_, value)| value.len() <= 16 * 1024));
    assert!(rows
        .iter()
        .all(|(key, _)| key == "social_profile_namespace_version" || key == &profile_key([1; 32])));
    let bytes = &rows
        .iter()
        .find(|(key, _)| key == &profile_key([1; 32]))
        .unwrap()
        .1;
    assert_eq!(
        bytes,
        &[b'S', b'P', b'1', 0]
            .into_iter()
            .chain([1; 32])
            .chain([0, 0, 0, 0, 0, 0, 0, 2])
            .chain([3, 0, 1, 2, b'4', b'2', 5, b'a', b'l', b'i', b'c', b'e'])
            .chain([255; 8])
            .chain([1, 0])
            .collect::<Vec<_>>()
    );
}

#[test]
fn deprecated_bit_preserves_x_cas_and_storage_roundtrip() {
    let scratch = Scratch::new();
    let mut store = scratch.store();
    store.create_social_profile([1; 32]).unwrap();
    let legacy = store
        .update_social_consent(
            [1; 32],
            0,
            ProfileConsent {
                reveal_open_positions: true,
                x_public_link: false,
            },
        )
        .unwrap();
    assert!(legacy.consent.reveal_open_positions);
    assert!(legacy.public().x_link.is_none());
    let x_only = store
        .update_social_consent(
            [1; 32],
            1,
            ProfileConsent {
                reveal_open_positions: legacy.consent.reveal_open_positions,
                x_public_link: true,
            },
        )
        .unwrap();
    assert!(x_only.consent.reveal_open_positions);
    assert!(x_only.consent.x_public_link);
    assert!(store
        .update_social_consent([1; 32], 1, ProfileConsent::default())
        .is_err());
    drop(store);
    let reopened = Store::open(scratch.db()).unwrap();
    assert_eq!(reopened.social_profile([1; 32]).unwrap(), Some(x_only));
}
