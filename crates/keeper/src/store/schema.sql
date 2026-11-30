CREATE TABLE meta (
    key TEXT PRIMARY KEY NOT NULL,
    value BLOB NOT NULL CHECK(typeof(value)='blob'),
    CHECK(key NOT IN ('schema_version','context_floor','demo_fixture_counter') OR length(value)=8),
    CHECK(key NOT IN ('schema_manifest','chain_genesis','chain_program','chain_digest') OR length(value)=32),
    CHECK(key NOT GLOB 'source_fault:*' OR length(value)=64)
) WITHOUT ROWID;
CREATE TABLE events (
    source INTEGER NOT NULL CHECK(source BETWEEN 0 AND 255),
    fixture BLOB NOT NULL CHECK(typeof(fixture)='blob' AND length(fixture)=8),
    seq BLOB NOT NULL CHECK(typeof(seq)='blob' AND length(seq)=8),
    action_id BLOB NOT NULL CHECK(typeof(action_id)='blob' AND length(action_id)=8),
    codec_version INTEGER NOT NULL CHECK(codec_version BETWEEN 1 AND 65535),
    normalized BLOB NOT NULL CHECK(typeof(normalized)='blob'),
    digest BLOB NOT NULL CHECK(typeof(digest)='blob' AND length(digest)=32),
    PRIMARY KEY(source,fixture,seq)
) WITHOUT ROWID;
CREATE TABLE projections (
    source INTEGER NOT NULL CHECK(source BETWEEN 0 AND 255),
    fixture BLOB NOT NULL CHECK(typeof(fixture)='blob' AND length(fixture)=8),
    seq BLOB NOT NULL CHECK(typeof(seq)='blob' AND length(seq)=8),
    bytes BLOB NOT NULL CHECK(typeof(bytes)='blob'),
    digest BLOB NOT NULL CHECK(typeof(digest)='blob' AND length(digest)=32),
    PRIMARY KEY(source,fixture),
    FOREIGN KEY(source,fixture,seq) REFERENCES events(source,fixture,seq) DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
CREATE TABLE outbox (
    id BLOB PRIMARY KEY NOT NULL CHECK(typeof(id)='blob' AND length(id)=32),
    command BLOB NOT NULL CHECK(typeof(command)='blob'),
    command_digest BLOB NOT NULL CHECK(typeof(command_digest)='blob' AND length(command_digest)=32),
    causal_digest BLOB NOT NULL CHECK(typeof(causal_digest)='blob' AND length(causal_digest)=32),
    source INTEGER NOT NULL CHECK(source BETWEEN 0 AND 255),
    fixture BLOB NOT NULL CHECK(typeof(fixture)='blob' AND length(fixture)=8),
    seq BLOB NOT NULL CHECK(typeof(seq)='blob' AND length(seq)=8),
    transport INTEGER NOT NULL CHECK(transport BETWEEN 0 AND 7),
    quarantine_reason TEXT,
    quarantine_source INTEGER CHECK(quarantine_source BETWEEN 0 AND 255),
    quarantine_fixture BLOB CHECK(quarantine_fixture IS NULL OR (typeof(quarantine_fixture)='blob' AND length(quarantine_fixture)=8)),
    quarantine_seq BLOB CHECK(quarantine_seq IS NULL OR (typeof(quarantine_seq)='blob' AND length(quarantine_seq)=8)),
    signed_bytes BLOB CHECK(signed_bytes IS NULL OR (typeof(signed_bytes)='blob' AND length(signed_bytes)>0)),
    signature BLOB CHECK(signature IS NULL OR (typeof(signature)='blob' AND length(signature)=64)),
    blockhash BLOB CHECK(blockhash IS NULL OR (typeof(blockhash)='blob' AND length(blockhash)=32)),
    last_valid_block_height BLOB CHECK(last_valid_block_height IS NULL OR (typeof(last_valid_block_height)='blob' AND length(last_valid_block_height)=8)),
    context_slot BLOB CHECK(context_slot IS NULL OR (typeof(context_slot)='blob' AND length(context_slot)=8)),
    packet_digest BLOB CHECK(packet_digest IS NULL OR (typeof(packet_digest)='blob' AND length(packet_digest)=32)),
    attempted INTEGER NOT NULL CHECK(attempted IN (0,1)),
    expired_without_attempt INTEGER NOT NULL DEFAULT 0 CHECK(expired_without_attempt IN (0,1)),
    accounts_satisfied INTEGER NOT NULL CHECK(accounts_satisfied IN (0,1)),
    observation_slot BLOB NOT NULL CHECK(typeof(observation_slot)='blob' AND length(observation_slot)=8),
    failure TEXT,
    CHECK((quarantine_reason IS NULL AND quarantine_source IS NULL AND quarantine_fixture IS NULL AND quarantine_seq IS NULL) OR
          (quarantine_reason IS NOT NULL AND quarantine_source IS NOT NULL AND quarantine_fixture IS NOT NULL AND quarantine_seq IS NOT NULL)),
    CHECK((transport=0 AND signed_bytes IS NULL AND signature IS NULL AND blockhash IS NULL AND last_valid_block_height IS NULL AND context_slot IS NULL AND packet_digest IS NULL AND attempted=0 AND accounts_satisfied=0) OR
          (transport<>0 AND signed_bytes IS NOT NULL AND signature IS NOT NULL AND blockhash IS NOT NULL AND last_valid_block_height IS NOT NULL AND context_slot IS NOT NULL AND packet_digest IS NOT NULL)),
    CHECK(attempted=0 OR transport<>1),
    CHECK(transport NOT IN (2,3,4,5,6) OR attempted=1 OR (transport IN (4,5,6) AND expired_without_attempt=1)),
    CHECK(expired_without_attempt=0 OR (attempted=0 AND transport IN (4,5,6,7))),
    CHECK((transport IN (5,7) AND failure IS NOT NULL) OR (transport NOT IN (5,7) AND failure IS NULL)),
    FOREIGN KEY(source,fixture,seq) REFERENCES events(source,fixture,seq) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(quarantine_source,quarantine_fixture,quarantine_seq) REFERENCES events(source,fixture,seq) DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;

CREATE TABLE demo_runs (
    match_id TEXT NOT NULL CHECK(typeof(match_id)='text' AND length(match_id) BETWEEN 1 AND 128 AND match_id NOT GLOB '*[^A-Za-z0-9_-]*'),
    run_id BLOB NOT NULL CHECK(typeof(run_id)='blob' AND length(run_id)=8 AND run_id>x'0000000000000000'),
    source_digest BLOB NOT NULL CHECK(typeof(source_digest)='blob' AND length(source_digest)=32),
    fixture BLOB NOT NULL UNIQUE CHECK(typeof(fixture)='blob' AND length(fixture)=8 AND fixture>=x'8000000000000000'),
    PRIMARY KEY(match_id,run_id)
) WITHOUT ROWID;

-- INDEX_SCHEMA_V4
CREATE TABLE index_state (key TEXT PRIMARY KEY NOT NULL, value BLOB NOT NULL CHECK(typeof(value)='blob')) WITHOUT ROWID;
