//! Wallet-scoped social metadata in the existing Store namespace.
//! These methods store payloads; the shared auth owner admits HTTP mutations.

use super::x_link::{EvidenceClass, OwnershipMethod, PreparedXLink, ProtocolBinding};
use crate::{
    auth::{AuthError, AuthResult, Resource, ServerAuthPolicy, VerifiedWalletPrincipal},
    store::{decode_u64, encode_u64, set_meta, Result, Store, StoreError},
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

const NAMESPACE: &str = "social_profile_namespace_version";
const PREFIX: &str = "social_profile/";
const VERSION: u64 = 1;
const MAX_RECORD_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProfileConsent {
    /// Deprecated SP1 bit0; retained for storage and authenticated compatibility.
    /// It never controls visibility of canonical public chain facts.
    pub reveal_open_positions: bool,
    pub x_public_link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XObservationMethod {
    OAuth2PkceS256,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XEvidenceClass {
    Simulated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XLinkObservation {
    pub x_id: String,
    pub handle: String,
    pub observed_at: u64,
    pub method: XObservationMethod,
    pub evidence: XEvidenceClass,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub wallet: [u8; 32],
    pub display_name: Option<String>,
    pub version: u64,
    pub consent: ProfileConsent,
    pub x_link: Option<XLinkObservation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicProfile {
    pub wallet: [u8; 32],
    pub display_name: Option<String>,
    pub version: u64,
    pub x_link: Option<XLinkObservation>,
}

impl Profile {
    pub fn public(&self) -> PublicProfile {
        PublicProfile {
            wallet: self.wallet,
            display_name: self.display_name.clone(),
            version: self.version,
            x_link: self.x_link.clone().filter(|_| self.consent.x_public_link),
        }
    }
}

fn refused(message: &str) -> StoreError {
    StoreError(format!("social profile: {message}"))
}

fn key(wallet: [u8; 32]) -> String {
    format!("{PREFIX}{}", bs58::encode(wallet).into_string())
}

fn wallet_from_key(value: &str) -> Result<[u8; 32]> {
    let encoded = value
        .strip_prefix(PREFIX)
        .ok_or_else(|| refused("invalid record key"))?;
    if encoded.len() > 44 {
        return Err(refused("invalid record key"));
    }
    let wallet: [u8; 32] = bs58::decode(encoded)
        .into_vec()
        .map_err(|_| refused("invalid record key"))?
        .try_into()
        .map_err(|_| refused("invalid record key"))?;
    if key(wallet) != value {
        return Err(refused("noncanonical record key"));
    }
    Ok(wallet)
}

fn bounded_meta_in(conn: &Connection, record_key: &str) -> Result<Option<Vec<u8>>> {
    let row: Option<(String, i64, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT typeof(value),length(value),CASE WHEN typeof(value)='blob' AND length(value)<=?2 THEN value ELSE NULL END FROM meta WHERE key=?1",
            params![record_key, MAX_RECORD_BYTES as i64],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((kind, length, Some(bytes)))
            if kind == "blob" && length >= 0 && length <= MAX_RECORD_BYTES as i64 =>
        {
            Ok(Some(bytes))
        }
        Some(_) => Err(refused("invalid or oversized record")),
    }
}

fn namespace_in(conn: &Connection) -> Result<()> {
    let bytes = bounded_meta_in(conn, NAMESPACE)?
        .ok_or_else(|| refused("explicit namespace migration required"))?;
    if decode_u64(&bytes)? != VERSION {
        return Err(refused("unsupported namespace version"));
    }
    Ok(())
}

fn display_valid(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(refused("invalid display name"));
    }
    Ok(())
}

fn observation_valid(value: &XLinkObservation) -> Result<()> {
    if value.x_id.is_empty()
        || value.x_id.len() > 20
        || value.x_id.starts_with('0')
        || !value.x_id.bytes().all(|byte| byte.is_ascii_digit())
        || value.x_id.parse::<u64>().is_err()
        || value.handle.is_empty()
        || value.handle.len() > 15
        || !value
            .handle
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(refused("invalid X observation"));
    }
    Ok(())
}

fn encode(profile: &Profile) -> Result<Vec<u8>> {
    if let Some(display) = &profile.display_name {
        display_valid(display)?;
    }
    if let Some(link) = &profile.x_link {
        observation_valid(link)?;
        if !profile.consent.x_public_link {
            return Err(refused("X observation without consent"));
        }
    }
    let mut bytes = b"SP1\0".to_vec();
    bytes.extend_from_slice(&profile.wallet);
    bytes.extend_from_slice(&encode_u64(profile.version));
    bytes.push(
        u8::from(profile.consent.reveal_open_positions)
            | (u8::from(profile.consent.x_public_link) << 1),
    );
    let display = profile.display_name.as_deref().unwrap_or("");
    bytes.push(display.len() as u8);
    bytes.extend_from_slice(display.as_bytes());
    match &profile.x_link {
        None => bytes.push(0),
        Some(link) => {
            bytes.push(1);
            bytes.push(link.x_id.len() as u8);
            bytes.extend_from_slice(link.x_id.as_bytes());
            bytes.push(link.handle.len() as u8);
            bytes.extend_from_slice(link.handle.as_bytes());
            bytes.extend_from_slice(&encode_u64(link.observed_at));
            bytes.push(match link.method {
                XObservationMethod::OAuth2PkceS256 => 1,
            });
            bytes.push(match link.evidence {
                XEvidenceClass::Simulated => 0,
            });
        }
    }
    Ok(bytes)
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        if self.0.len() < length {
            return Err(refused("truncated record"));
        }
        let (value, rest) = self.0.split_at(length);
        self.0 = rest;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn text(&mut self, max: usize) -> Result<String> {
        let length = usize::from(self.byte()?);
        if length > max {
            return Err(refused("oversized text"));
        }
        std::str::from_utf8(self.take(length)?)
            .map(str::to_owned)
            .map_err(|_| refused("invalid UTF-8"))
    }
}

fn decode(bytes: &[u8], wallet: [u8; 32]) -> Result<Profile> {
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(refused("oversized record"));
    }
    let mut reader = Reader(bytes);
    if reader.take(4)? != b"SP1\0" || reader.take(32)? != wallet {
        return Err(refused("unsupported record or wallet mismatch"));
    }
    let version = decode_u64(reader.take(8)?)?;
    let flags = reader.byte()?;
    if flags & !3 != 0 {
        return Err(refused("unknown consent flags"));
    }
    let consent = ProfileConsent {
        reveal_open_positions: flags & 1 != 0,
        x_public_link: flags & 2 != 0,
    };
    let display = reader.text(64)?;
    let display_name = (!display.is_empty()).then_some(display);
    let x_link = match reader.byte()? {
        0 => None,
        1 => {
            let x_id = reader.text(20)?;
            let handle = reader.text(15)?;
            let observed_at = decode_u64(reader.take(8)?)?;
            if reader.byte()? != 1 || reader.byte()? != 0 {
                return Err(refused("unknown observation method or evidence"));
            }
            Some(XLinkObservation {
                x_id,
                handle,
                observed_at,
                method: XObservationMethod::OAuth2PkceS256,
                evidence: XEvidenceClass::Simulated,
            })
        }
        _ => return Err(refused("unknown X observation tag")),
    };
    if !reader.0.is_empty() {
        return Err(refused("trailing record bytes"));
    }
    let profile = Profile {
        wallet,
        display_name,
        version,
        consent,
        x_link,
    };
    // Encoding validates semantic constraints and is unique for accepted values.
    if encode(&profile)? != bytes {
        return Err(refused("noncanonical record"));
    }
    Ok(profile)
}

fn profile_record_in(conn: &Connection, wallet: [u8; 32]) -> Result<Option<(Profile, Vec<u8>)>> {
    namespace_in(conn)?;
    bounded_meta_in(conn, &key(wallet))?
        .map(|bytes| Ok((decode(&bytes, wallet)?, bytes)))
        .transpose()
}

/// Reads the current payload inside the shared owner's transaction.
pub(crate) fn social_profile_in(tx: &Transaction<'_>, wallet: [u8; 32]) -> Result<Option<Profile>> {
    Ok(profile_record_in(tx, wallet)?.map(|(profile, _)| profile))
}

pub(crate) fn create_social_profile_in(tx: &Transaction<'_>, wallet: [u8; 32]) -> Result<Profile> {
    if social_profile_in(tx, wallet)?.is_some() {
        return Err(refused("profile already exists"));
    }
    let profile = Profile {
        wallet,
        display_name: None,
        version: 0,
        consent: ProfileConsent::default(),
        x_link: None,
    };
    let affected = tx.execute(
        "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO NOTHING",
        params![key(wallet), encode(&profile)?],
    )?;
    if affected != 1 {
        return Err(refused("profile creation conflict"));
    }
    Ok(profile)
}

fn update_in<F>(
    tx: &Transaction<'_>,
    wallet: [u8; 32],
    expected_version: u64,
    update: F,
) -> Result<Profile>
where
    F: FnOnce(&mut Profile) -> Result<()>,
{
    let (mut profile, previous) =
        profile_record_in(tx, wallet)?.ok_or_else(|| refused("profile not found"))?;
    if profile.version != expected_version {
        return Err(refused("profile version conflict"));
    }
    profile.version = profile
        .version
        .checked_add(1)
        .ok_or_else(|| refused("profile version exhausted"))?;
    update(&mut profile)?;
    let affected = tx.execute(
        "UPDATE meta SET value=?1 WHERE key=?2 AND value=?3",
        params![encode(&profile)?, key(wallet), previous],
    )?;
    if affected != 1 {
        return Err(refused("profile version conflict"));
    }
    Ok(profile)
}

pub(crate) fn update_social_profile_in(
    tx: &Transaction<'_>,
    wallet: [u8; 32],
    expected_version: u64,
    display_name: Option<&str>,
) -> Result<Profile> {
    if let Some(display) = display_name {
        display_valid(display)?;
    }
    update_in(tx, wallet, expected_version, |profile| {
        profile.display_name = display_name.map(str::to_owned);
        Ok(())
    })
}

pub(crate) fn update_social_consent_in(
    tx: &Transaction<'_>,
    wallet: [u8; 32],
    expected_version: u64,
    consent: ProfileConsent,
) -> Result<Profile> {
    update_in(tx, wallet, expected_version, |profile| {
        profile.consent = consent;
        if !consent.x_public_link {
            profile.x_link = None;
        }
        Ok(())
    })
}

pub(crate) fn link_social_x_in(
    tx: &Transaction<'_>,
    wallet: [u8; 32],
    expected_version: u64,
    observation: XLinkObservation,
) -> Result<Profile> {
    update_in(tx, wallet, expected_version, |profile| {
        if !profile.consent.x_public_link {
            return Err(refused("express X-link consent required"));
        }
        profile.x_link = Some(observation);
        Ok(())
    })
}

pub(crate) fn unlink_social_x_in(
    tx: &Transaction<'_>,
    wallet: [u8; 32],
    expected_version: u64,
) -> Result<Profile> {
    update_in(tx, wallet, expected_version, |profile| {
        profile.consent.x_public_link = false;
        profile.x_link = None;
        Ok(())
    })
}

fn current_verified_profile_in(
    tx: &Transaction<'_>,
    principal: &VerifiedWalletPrincipal,
) -> AuthResult<Profile> {
    social_profile_in(tx, principal.wallet().to_bytes())
        .map_err(|_| AuthError::StorageUnavailable)?
        .ok_or(AuthError::Refused)
}

fn check_verified_version_in(
    tx: &Transaction<'_>,
    principal: &VerifiedWalletPrincipal,
    expected_version: u64,
) -> AuthResult<()> {
    let profile = current_verified_profile_in(tx, principal)?;
    if profile.version != expected_version || profile.version == u64::MAX {
        return Err(AuthError::Refused);
    }
    Ok(())
}

fn verified_x_binding_in(
    tx: &Transaction<'_>,
    principal: &VerifiedWalletPrincipal,
) -> AuthResult<ProtocolBinding> {
    let profile = current_verified_profile_in(tx, principal)?;
    if !profile.consent.x_public_link || profile.version == u64::MAX {
        return Err(AuthError::Refused);
    }
    Ok(ProtocolBinding::new(
        principal.wallet().to_bytes(),
        principal.session_version(),
        principal.session_binding(),
        principal.genesis(),
        principal.program().to_bytes(),
        principal.expires_at(),
        profile.version,
        profile.version,
        profile.consent.x_public_link,
    ))
}

impl Store {
    /// Reads only the current principal's metadata under the common access fence.
    /// No profile is created and the legacy SP1 payload remains byte-compatible.
    pub fn read_verified_social_profile<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        clock: C,
    ) -> AuthResult<Option<Profile>>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(
            policy,
            principal,
            Resource::Profile,
            clock,
            |tx, current| {
                social_profile_in(tx, current.wallet().to_bytes())
                    .map_err(|_| AuthError::StorageUnavailable)
            },
        )
    }

    /// Derives the mutation wallet from the common verified principal.
    /// The existing owner checks its current session and chain on both sides of
    /// the same transaction that creates the payload.
    pub fn create_verified_social_profile<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        clock: C,
    ) -> AuthResult<Profile>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(
            policy,
            principal,
            Resource::Profile,
            clock,
            |tx, current| {
                let wallet = current.wallet().to_bytes();
                if social_profile_in(tx, wallet)
                    .map_err(|_| AuthError::StorageUnavailable)?
                    .is_some()
                {
                    return Err(AuthError::Refused);
                }
                create_social_profile_in(tx, wallet).map_err(|_| AuthError::StorageUnavailable)
            },
        )
    }

    pub fn update_verified_social_profile<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        expected_version: u64,
        display_name: Option<&str>,
        clock: C,
    ) -> AuthResult<Profile>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(
            policy,
            principal,
            Resource::Profile,
            clock,
            |tx, current| {
                check_verified_version_in(tx, current, expected_version)?;
                if let Some(display) = display_name {
                    display_valid(display).map_err(|_| AuthError::Refused)?;
                }
                update_social_profile_in(
                    tx,
                    current.wallet().to_bytes(),
                    expected_version,
                    display_name,
                )
                .map_err(|_| AuthError::StorageUnavailable)
            },
        )
    }

    pub fn update_verified_social_consent<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        expected_version: u64,
        consent: ProfileConsent,
        clock: C,
    ) -> AuthResult<Profile>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(
            policy,
            principal,
            Resource::Privacy,
            clock,
            |tx, current| {
                check_verified_version_in(tx, current, expected_version)?;
                update_social_consent_in(tx, current.wallet().to_bytes(), expected_version, consent)
                    .map_err(|_| AuthError::StorageUnavailable)
            },
        )
    }

    pub fn unlink_verified_social_x<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        expected_version: u64,
        clock: C,
    ) -> AuthResult<Profile>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(policy, principal, Resource::X, clock, |tx, current| {
            check_verified_version_in(tx, current, expected_version)?;
            unlink_social_x_in(tx, current.wallet().to_bytes(), expected_version)
                .map_err(|_| AuthError::StorageUnavailable)
        })
    }

    /// Returns protocol context, never an independently usable auth credential.
    /// Begin/callback use this current snapshot; commit obtains it again inside
    /// the native owner's transaction before applying the aggregate payload CAS.
    pub fn verified_social_x_binding<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        clock: C,
    ) -> AuthResult<ProtocolBinding>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(policy, principal, Resource::X, clock, verified_x_binding_in)
    }

    /// The provider exchange has already completed outside SQL. Only the
    /// minimal observation and exact current session/consent/link CAS enter
    /// this synchronous native commit fence.
    pub fn commit_verified_social_x<C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        prepared: &PreparedXLink,
        mut clock: C,
    ) -> AuthResult<Profile>
    where
        C: FnMut() -> AuthResult<u64>,
    {
        self.commit_wallet_protected(
            policy,
            principal,
            Resource::X,
            || {
                let now = clock()?;
                prepared
                    .validate_commit_time(now)
                    .map_err(|_| AuthError::Refused)?;
                Ok(now)
            },
            |tx, current| {
                let binding = verified_x_binding_in(tx, current)?;
                if &binding != prepared.expected_binding() {
                    return Err(AuthError::Refused);
                }
                let observed = prepared.observation();
                let observation = XLinkObservation {
                    x_id: observed.x_user_id.clone(),
                    handle: observed.handle.clone(),
                    observed_at: observed.observed_at_unix_s,
                    method: match observed.method {
                        OwnershipMethod::Oauth2PkceS256UsersMe => {
                            XObservationMethod::OAuth2PkceS256
                        }
                    },
                    evidence: match observed.evidence_class {
                        EvidenceClass::Simulated => XEvidenceClass::Simulated,
                    },
                };
                link_social_x_in(
                    tx,
                    current.wallet().to_bytes(),
                    binding.link_version(),
                    observation,
                )
                .map_err(|_| AuthError::StorageUnavailable)
            },
        )
    }

    pub fn migrate_social(&mut self) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let records = {
            let mut statement =
                tx.prepare("SELECT key FROM meta WHERE key GLOB 'social_profile/*'")?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        match bounded_meta_in(&tx, NAMESPACE)? {
            Some(_) => namespace_in(&tx)?,
            None if records.is_empty() => set_meta(&tx, NAMESPACE, &encode_u64(VERSION))?,
            None => return Err(refused("unversioned profile records")),
        }
        for record_key in records {
            let wallet = wallet_from_key(&record_key)?;
            let bytes = bounded_meta_in(&tx, &record_key)?
                .ok_or_else(|| refused("missing profile during migration"))?;
            decode(&bytes, wallet)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn social_profile(&self, wallet: [u8; 32]) -> Result<Option<Profile>> {
        Ok(profile_record_in(&self.conn, wallet)?.map(|(profile, _)| profile))
    }

    fn write_social<T, F>(&mut self, write: F) -> Result<T>
    where
        F: FnOnce(&Transaction<'_>) -> Result<T>,
    {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = write(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    pub fn create_social_profile(&mut self, wallet: [u8; 32]) -> Result<Profile> {
        self.write_social(|tx| create_social_profile_in(tx, wallet))
    }

    pub fn update_social_profile(
        &mut self,
        wallet: [u8; 32],
        expected_version: u64,
        display_name: Option<&str>,
    ) -> Result<Profile> {
        self.write_social(|tx| update_social_profile_in(tx, wallet, expected_version, display_name))
    }

    pub fn update_social_consent(
        &mut self,
        wallet: [u8; 32],
        expected_version: u64,
        consent: ProfileConsent,
    ) -> Result<Profile> {
        self.write_social(|tx| update_social_consent_in(tx, wallet, expected_version, consent))
    }

    pub fn link_social_x(
        &mut self,
        wallet: [u8; 32],
        expected_version: u64,
        observation: XLinkObservation,
    ) -> Result<Profile> {
        self.write_social(|tx| link_social_x_in(tx, wallet, expected_version, observation))
    }

    pub fn unlink_social_x(&mut self, wallet: [u8; 32], expected_version: u64) -> Result<Profile> {
        self.write_social(|tx| unlink_social_x_in(tx, wallet, expected_version))
    }
}
