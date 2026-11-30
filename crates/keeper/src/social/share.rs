//! Pinned public financial cards. HTTP, profile admission and cache retention
//! remain with the existing API owner; this module performs no external I/O.

use crate::indexer::read_api::{
    AnalyticsView, CompletedPositionContextDto, FinancialReadModel, FinancialRowDto,
    OpenPositionDto, ReadApiError, ReadPeriod, ReadQuery, ReadSnapshotCache,
};
use crate::social::profile::PublicProfile;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareSelection {
    pub market_id: [u8; 32],
    pub period: ReadPeriod,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    Read(ReadApiError),
    UnknownMarket,
    InvalidPage,
    WalletChanged,
    ConsentChanged,
    Expired,
}
impl std::fmt::Display for ShareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "share refused: {self:?}")
    }
}
impl std::error::Error for ShareError {}
impl From<ReadApiError> for ShareError {
    fn from(error: ReadApiError) -> Self {
        Self::Read(error)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ShareMetadata {
    pub schema_version: u8,
    pub profile_version: Option<String>,
    pub financial_snapshot_id: String,
    pub wallet: String,
    pub market: String,
    pub market_id: String,
    pub period: String,
    pub snapshot_id: String,
    pub as_of: String,
    pub as_of_unix: String,
    pub commitment: String,
    pub expires_at: String,
    pub referrer_target: String,
    pub title: String,
    pub description: String,
    pub stats: Value,
    pub position: Option<FinancialRowDto>,
    pub position_context: Option<CompletedPositionContextDto>,
    pub coverage: Value,
    pub open_positions: Vec<OpenPositionDto>,
}

#[derive(Clone, Debug)]
pub struct ShareCard {
    pub metadata: ShareMetadata,
    pub html: String,
}

/// Pinned chain facts retain the optional metadata version separately.
/// The API must recheck the latest committed metadata presence/version.
pub struct ShareSnapshot {
    wallet: [u8; 32],
    profile_version: Option<u64>,
    expires_at: u64,
    metadata: ShareMetadata,
}

impl ShareSnapshot {
    pub fn pin(
        model: &FinancialReadModel,
        cache: &mut ReadSnapshotCache,
        profile: &PublicProfile,
        selection: ShareSelection,
        now_seconds: u64,
    ) -> Result<Self, ShareError> {
        Self::pin_public(
            model,
            cache,
            profile.wallet,
            Some(profile),
            selection,
            now_seconds,
        )
    }

    pub fn pin_public(
        model: &FinancialReadModel,
        cache: &mut ReadSnapshotCache,
        wallet_key: [u8; 32],
        profile: Option<&PublicProfile>,
        selection: ShareSelection,
        now_seconds: u64,
    ) -> Result<Self, ShareError> {
        if profile.is_some_and(|profile| profile.wallet != wallet_key) {
            return Err(ShareError::WalletChanged);
        }
        let market = model
            .market_address(selection.market_id)
            .ok_or(ShareError::UnknownMarket)?;
        let wallet = bs58::encode(wallet_key).into_string();
        let market_address = bs58::encode(market).into_string();
        let market_id: String = selection
            .market_id
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let query = ReadQuery {
            period: selection.period,
            ..ReadQuery::portfolio(wallet_key)
        };
        let page = cache.query(model, &query, None, now_seconds)?;
        // Root admission is lifetime proof, independent of selected-period or
        // per-position availability. Reuse the existing immutable model owner.
        let root_coverage = model
            .wallet_analytics(wallet_key, AnalyticsView::Summary, ReadPeriod::AllTime)?
            .coverage;
        let rows = page["rows"].as_array().ok_or(ShareError::InvalidPage)?;
        if rows.len() != 1 || rows[0]["wallet"] != wallet {
            return Err(ShareError::InvalidPage);
        }
        let stats = rows[0].clone();
        let position =
            model.completed_position(wallet_key, selection.market_id, selection.period)?;
        let position_context =
            model.completed_position_context(wallet_key, selection.market_id, selection.period)?;
        let expires_at = field(&page, "expires_at")?;
        let expires_at_value = expires_at
            .parse::<u64>()
            .map_err(|_| ShareError::InvalidPage)?;
        // Select directly before any list capacity/pagination. Unrelated public
        // positions must not hide the explicitly requested market.
        let open_positions = model
            .open_position(wallet_key, selection.market_id)?
            .into_iter()
            .collect::<Vec<_>>();
        let period = field(&page, "period")?;
        let as_of = field(&page, "as_of")?;
        let as_of_unix = field(&page, "as_of_unix")?;
        let profile_version = profile.map(|profile| profile.version);
        let snapshot_id = snapshot_digest(
            &field(&page, "snapshot_id")?,
            market,
            profile_version,
            &as_of_unix,
            &position,
            &position_context,
        )?;
        let display = profile
            .and_then(|profile| profile.display_name.as_deref())
            .unwrap_or(&wallet);
        let title = format!("{display} — Flashpoint");
        let amounts = if stats["availability"] == "available" {
            let profit = field(&stats, "profit")?;
            let gross = field(&stats, "gross")?;
            format!("Profit (USDC atomic): {profit}. Gross (USDC atomic): {gross}.")
        } else {
            "Unavailable completed financial stats.".into()
        };
        let description = format!("Completed {period}. {amounts} Finalized at slot {as_of}.");
        let metadata = ShareMetadata {
            schema_version: 2,
            financial_snapshot_id: field(&page, "snapshot_id")?,
            profile_version: profile_version.map(|version| version.to_string()),
            wallet,
            market: market_address,
            market_id: market_id.clone(),
            period,
            snapshot_id,
            as_of,
            as_of_unix,
            commitment: field(&page, "commitment")?,
            expires_at,
            referrer_target: format!(
                "/markets/{market_id}?referrer={}",
                bs58::encode(wallet_key).into_string()
            ),
            title,
            description,
            stats,
            position,
            position_context,
            coverage: serde_json::to_value(root_coverage).map_err(|_| ShareError::InvalidPage)?,
            open_positions,
        };
        Ok(Self {
            wallet: wallet_key,
            profile_version,
            expires_at: expires_at_value,
            metadata,
        })
    }

    /// Binds the existing immutable analytics root admitted by the API/cache.
    /// This happens exactly once, before the snapshot enters the share cache.
    pub fn bind_financial_snapshot(
        mut self,
        snapshot_id: &str,
        root_expires_at: u64,
    ) -> Result<Self, ShareError> {
        if root_expires_at == 0
            || snapshot_id.len() != 64
            || !snapshot_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(ShareError::InvalidPage);
        }
        let mut digest = Sha256::new();
        digest.update(b"flashpoint-share-financial-root-v2\0");
        digest.update(self.metadata.snapshot_id.as_bytes());
        digest.update(snapshot_id.as_bytes());
        self.metadata.snapshot_id = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.metadata.financial_snapshot_id = snapshot_id.into();
        self.expires_at = self.expires_at.min(root_expires_at);
        self.metadata.expires_at = self.expires_at.to_string();
        Ok(self)
    }

    pub fn render(
        &self,
        current_profile: &PublicProfile,
        now_seconds: u64,
    ) -> Result<ShareCard, ShareError> {
        self.render_public(current_profile.wallet, Some(current_profile), now_seconds)
    }

    pub fn render_public(
        &self,
        wallet: [u8; 32],
        current_profile: Option<&PublicProfile>,
        now_seconds: u64,
    ) -> Result<ShareCard, ShareError> {
        if wallet != self.wallet || current_profile.is_some_and(|profile| profile.wallet != wallet)
        {
            return Err(ShareError::WalletChanged);
        }
        if current_profile.map(|profile| profile.version) != self.profile_version {
            return Err(ShareError::ConsentChanged);
        }
        if now_seconds >= self.expires_at {
            return Err(ShareError::Expired);
        }
        let metadata = self.metadata.clone();
        let title = escape(&metadata.title);
        let description = escape(&metadata.description);
        let mut html = format!(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
             <title>{title}</title><meta property=\"og:title\" content=\"{title}\">\
             <meta property=\"og:description\" content=\"{description}\"></head>\
             <body><main><h1>{title}</h1><p>{description}</p>\
             <p>Wallet: {}</p><p>As of UTC seconds: {}</p>",
            escape(&metadata.wallet),
            escape(&metadata.as_of_unix),
        );
        for position in &metadata.open_positions {
            html.push_str("<section><h2>Open position</h2>");
            html.push_str(&format!("<p>Market: {}</p>", escape(&position.market)));
            if position.availability == "available" {
                if let Some(gross) = &position.gross {
                    html.push_str(&format!("<p>Gross (USDC atomic): {}</p>", escape(gross)));
                }
                if let Some(shares) = &position.shares_q64 {
                    html.push_str(&format!(
                        "<p>Shares (Q64): {}</p>",
                        escape(&shares.join(", "))
                    ));
                }
            } else {
                html.push_str("<p>Unavailable open position.</p>");
            }
            html.push_str("</section>");
        }
        html.push_str(&format!(
            "<a href=\"{}\">View market and review referral</a></main></body></html>",
            escape(&metadata.referrer_target),
        ));
        Ok(ShareCard { metadata, html })
    }
}

fn field(value: &Value, name: &str) -> Result<String, ShareError> {
    value[name]
        .as_str()
        .map(str::to_owned)
        .ok_or(ShareError::InvalidPage)
}

fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn snapshot_digest(
    read_snapshot_id: &str,
    market: [u8; 32],
    profile_version: Option<u64>,
    as_of_unix: &str,
    position: &Option<FinancialRowDto>,
    context: &Option<CompletedPositionContextDto>,
) -> Result<String, ShareError> {
    let mut snapshot = Sha256::new();
    snapshot.update(b"flashpoint-share-snapshot-v3\0");
    snapshot.update(read_snapshot_id.as_bytes());
    snapshot.update(market);
    snapshot.update([u8::from(profile_version.is_some())]);
    if let Some(version) = profile_version {
        snapshot.update(version.to_be_bytes());
    }
    snapshot.update(as_of_unix.as_bytes());
    snapshot.update([0]);
    snapshot.update(serde_json::to_vec(&(position, context)).map_err(|_| ShareError::InvalidPage)?);
    Ok(snapshot
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
pub(crate) mod snapshot_tests {
    use super::*;
    fn context() -> CompletedPositionContextDto {
        CompletedPositionContextDto {
            kind: "equalizer",
            wallet: "wallet".into(),
            market: "market".into(),
            market_id: "id".into(),
            period: "all-time".into(),
            source_id: "7".into(),
            fixture_id: "91".into(),
            status: "resolved",
            k: "2".into(),
            template_id: "1".into(),
            template_version: "1".into(),
            question_key: "key".into(),
            equalizer_side: "2".into(),
            equalizer_period: "2".into(),
            selected_outcome: "0".into(),
            winning_outcome: "0".into(),
        }
    }
    #[test]
    pub(crate) fn snapshot_v3_binds_the_complete_context_and_existing_profile_market_time_inputs() {
        let admitted = Some(context());
        let digest =
            snapshot_digest("read", [1; 32], Some(1), "1800000000", &None, &admitted).unwrap();
        let absent =
            snapshot_digest("read", [1; 32], None, "1800000000", &None, &admitted).unwrap();
        let zero =
            snapshot_digest("read", [1; 32], Some(0), "1800000000", &None, &admitted).unwrap();
        assert_ne!(absent, zero);
        assert_ne!(absent, digest);
        assert_ne!(zero, digest);
        let mut expected = Sha256::new();
        expected.update(b"flashpoint-share-snapshot-v3\0read");
        expected.update([1; 32]);
        expected.update([1]);
        expected.update(1u64.to_be_bytes());
        expected.update(b"1800000000");
        expected.update([0]);
        expected.update(serde_json::to_vec(&(None::<FinancialRowDto>, &admitted)).unwrap());
        let expected: String = expected
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(digest, expected);
        assert_ne!(
            digest,
            snapshot_digest("read", [1; 32], Some(1), "1800000000", &None, &None).unwrap()
        );
        for field in 0..14 {
            let mut changed = context();
            let target = match field {
                0 => &mut changed.wallet,
                1 => &mut changed.market,
                2 => &mut changed.market_id,
                3 => &mut changed.period,
                4 => &mut changed.source_id,
                5 => &mut changed.fixture_id,
                6 => &mut changed.k,
                7 => &mut changed.template_id,
                8 => &mut changed.template_version,
                9 => &mut changed.question_key,
                10 => &mut changed.equalizer_side,
                11 => &mut changed.equalizer_period,
                12 => &mut changed.selected_outcome,
                _ => &mut changed.winning_outcome,
            };
            target.push('x');
            assert_ne!(
                digest,
                snapshot_digest(
                    "read",
                    [1; 32],
                    Some(1),
                    "1800000000",
                    &None,
                    &Some(changed)
                )
                .unwrap()
            );
        }
        for other in [
            snapshot_digest("other", [1; 32], Some(1), "1800000000", &None, &admitted),
            snapshot_digest("read", [2; 32], Some(1), "1800000000", &None, &admitted),
            snapshot_digest("read", [1; 32], Some(2), "1800000000", &None, &admitted),
            snapshot_digest("read", [1; 32], Some(1), "1800000001", &None, &admitted),
        ] {
            assert_ne!(digest, other.unwrap());
        }
    }
}
