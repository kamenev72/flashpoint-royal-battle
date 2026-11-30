use flashpoint_keeper::{
    api::{CacheContext, ProjectionCache},
    events::{encode_revision, ActionV1, ClockV1, RevisionV1, StatsEvidenceV1},
    planner::{
        ChainSnapshotV1, MarketFactV1, MarketIdentityV1, MarketStatusV1, ObservedMarketV1,
        VoidReasonV1,
    },
    reducer::{decode_projection, reduce, DesiredSourceV1, ReducerConfig},
    store::{digest_bytes, Projection},
};
use market_client::templates::FullTermsV1;
pub fn fixture() -> (DesiredSourceV1, ChainSnapshotV1, CacheContext) {
    let config = ReducerConfig {
        source: 7,
        fixture: 91,
        archive_digest: [17; 32],
        first_seq: 2,
        ttl_ms: 300_000,
    };
    let mut projection = None;
    for (seq, action, side, score) in [
        (2, ActionV1::Connected, None, [0, 0]),
        (3, ActionV1::Status, None, [0, 0]),
        (4, ActionV1::Goal, Some(1), [1, 0]),
    ] {
        let r = RevisionV1 {
            version: 1,
            source: 7,
            fixture: 91,
            seq,
            action_id: seq + 100,
            ts: seq * 1000,
            clock: Some(ClockV1 {
                milliseconds: seq * 1000,
                running: Some(true),
            }),
            status_id: Some(2),
            confirmed: side.map(|_| true),
            scoring_side: side,
            stats: StatsEvidenceV1::Full {
                side1: score[0],
                side2: score[1],
            },
            action,
            witness: None,
        };
        let event = encode_revision(&r).unwrap();
        let effects = reduce(projection.as_ref(), &event, &config).unwrap();
        projection = Some(Projection {
            cursor: event.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
    }
    let source = decode_projection(&projection.unwrap(), &config).unwrap();
    let mut facts: Vec<_> = source
        .markets
        .iter()
        .map(|m| {
            let identity =
                MarketIdentityV1::from_terms(&FullTermsV1::decode(&m.original_terms).unwrap())
                    .unwrap();
            let active_slot = anchor_lang::prelude::Pubkey::find_program_address(
                &[b"market", &identity.market_id],
                &market_client::ID,
            )
            .0
            .to_bytes();
            let k = identity.k;
            MarketFactV1 {
                identity,
                active_slot: Some(active_slot),
                market: Some(ObservedMarketV1 {
                    account_version: 1,
                    status: MarketStatusV1::Paused,
                    epoch: u32::MAX,
                    lifecycle_seq: u64::MAX,
                    event_seq: u64::MAX,
                    admission_deadline_slot: u64::MAX,
                    winning_outcome: 0,
                    void_reason: VoidReasonV1::None,
                    resolution_ref: [0; 32],
                    winning_shares: 0,
                    outcome_shares: vec![u128::MAX; k as usize],
                    paid_winnings: 0,
                    paid_cashback: 0,
                    paid_refunds: 0,
                }),
            }
        })
        .collect();
    facts.sort_by_key(|f| f.identity.market_id);
    let snapshot = ChainSnapshotV1 {
        version: 1,
        genesis: [13; 32],
        program: market_client::ID.to_bytes(),
        source: 7,
        fixture: 91,
        context_slot: u64::MAX,
        facts,
    };
    let context = CacheContext {
        genesis: [13; 32],
        program: market_client::ID.to_bytes(),
        slot_floor: u64::MAX,
        source_age_ms: None,
        stale: true,
    };
    (source, snapshot, context)
}
pub fn cache() -> ProjectionCache {
    let (s, c, x) = fixture();
    ProjectionCache::new(&s, Some(&c), x).unwrap()
}
