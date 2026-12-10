//! Explicit migration of selected legacy password envelopes into replacement
//! PBKDF2 verifiers. This is not a parser for the native Identity Agent database.

use crate::password::{
    MAX_PASSWORD_BYTES, MAX_PASSWORD_USERS, MAX_USERNAME_BYTES, PasswordConfigError,
    PasswordDatabase, PasswordUserInput,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use openssl::{
    pkcs7::{Pkcs7, Pkcs7Flags},
    pkcs12::Pkcs12,
    provider::Provider,
};
use serde::Deserialize;
use std::{collections::BTreeSet, error, fmt, sync::OnceLock};
use zeroize::Zeroizing;

pub const MAX_SELECTED_EXPORT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_PASSWORD_ENVELOPE_BYTES: usize = 64 * 1024;
pub const MAX_MIGRATION_PKCS12_BYTES: usize = 1024 * 1024;
pub const MAX_MIGRATION_PKCS12_PASSWORD_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialMigrationError {
    InputLimit,
    InvalidExport,
    InvalidCredentials,
    InvalidEnvelope,
    InvalidPassword,
    Provisioning(PasswordConfigError),
}

impl fmt::Display for CredentialMigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InputLimit => "credential migration input exceeds its configured bound",
            Self::InvalidExport => "selected-user credential export is invalid",
            Self::InvalidCredentials => "credential migration recipient could not be opened",
            Self::InvalidEnvelope => "selected-user password envelope could not be decrypted",
            Self::InvalidPassword => "selected-user password is empty, oversized or not UTF-8",
            Self::Provisioning(_) => "migrated password verifier provisioning failed",
        })
    }
}

impl error::Error for CredentialMigrationError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectedExport {
    users: Vec<SelectedUser>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectedUser {
    username: String,
    encrypted_password: String,
}

fn ensure_legacy_providers() -> Result<(), CredentialMigrationError> {
    // Provider loading changes OpenSSL's process-wide default context. Dropping
    // the last explicit lease can disable later unrelated digest/cipher calls,
    // including when opening the recipient fails. Keep each successful lease
    // independently so a failed legacy load cannot unload the default provider.
    static DEFAULT: OnceLock<Result<Provider, CredentialMigrationError>> = OnceLock::new();
    static LEGACY: OnceLock<Result<Provider, CredentialMigrationError>> = OnceLock::new();
    for (lease, name) in [(&DEFAULT, "default"), (&LEGACY, "legacy")] {
        lease
            .get_or_init(|| {
                Provider::load(None, name).map_err(|_| CredentialMigrationError::InvalidCredentials)
            })
            .as_ref()
            .map_err(|error| *error)?;
    }
    Ok(())
}

///
/// No I/O is performed and no plaintext is returned. Every account must decrypt
/// and validate before any password verifier is derived. Returned Rust plaintext
/// buffers are zeroized on success and on every failure path; OpenSSL owns its
/// internal allocations. The caller owns its input
/// PKCS12/password buffers and must store the returned verifier bytes privately.
pub fn migrate_selected_legacy_users_json(
    selected_export: &[u8],
    pkcs12_der: &[u8],
    pkcs12_password: &[u8],
) -> Result<Vec<u8>, CredentialMigrationError> {
    if selected_export.len() > MAX_SELECTED_EXPORT_BYTES
        || pkcs12_der.len() > MAX_MIGRATION_PKCS12_BYTES
        || pkcs12_password.len() > MAX_MIGRATION_PKCS12_PASSWORD_BYTES
    {
        return Err(CredentialMigrationError::InputLimit);
    }
    let export: SelectedExport = serde_json::from_slice(selected_export)
        .map_err(|_| CredentialMigrationError::InvalidExport)?;
    if export.users.is_empty() || export.users.len() > MAX_PASSWORD_USERS {
        return Err(CredentialMigrationError::InvalidExport);
    }
    let mut names = BTreeSet::new();
    for user in &export.users {
        if user.username.is_empty()
            || user.username.len() > MAX_USERNAME_BYTES
            || user.username.chars().any(char::is_control)
            || !names.insert(&user.username)
            || user.encrypted_password.is_empty()
            || user.encrypted_password.len() > MAX_PASSWORD_ENVELOPE_BYTES
        {
            return Err(CredentialMigrationError::InvalidExport);
        }
    }
    let password = std::str::from_utf8(pkcs12_password)
        .map_err(|_| CredentialMigrationError::InvalidCredentials)?;
    if pkcs12_der.is_empty() || password.contains('\0') {
        return Err(CredentialMigrationError::InvalidCredentials);
    }
    // Some historical PKCS12 containers use legacy OpenSSL ciphers.
    ensure_legacy_providers()?;
    let recipient = Pkcs12::from_der(pkcs12_der)
        .and_then(|container| container.parse2(password))
        .map_err(|_| CredentialMigrationError::InvalidCredentials)?;
    let key = recipient
        .pkey
        .ok_or(CredentialMigrationError::InvalidCredentials)?;
    let certificate = recipient
        .cert
        .ok_or(CredentialMigrationError::InvalidCredentials)?;
    if !certificate
        .public_key()
        .map_err(|_| CredentialMigrationError::InvalidCredentials)?
        .public_eq(&key)
    {
        return Err(CredentialMigrationError::InvalidCredentials);
    }
    let mut plaintexts = Vec::with_capacity(export.users.len());
    for user in &export.users {

        let der = STANDARD
            .decode(&user.encrypted_password)
            .map_err(|_| CredentialMigrationError::InvalidEnvelope)?;
        let plaintext = Zeroizing::new(
            Pkcs7::from_der(&der)
                .and_then(|envelope| envelope.decrypt(&key, &certificate, Pkcs7Flags::BINARY))
                .map_err(|_| CredentialMigrationError::InvalidEnvelope)?,
        );
        if plaintext.is_empty()
            || plaintext.len() > MAX_PASSWORD_BYTES
            || std::str::from_utf8(&plaintext).is_err()
        {
            return Err(CredentialMigrationError::InvalidPassword);
        }
        plaintexts.push(plaintext);
    }
    let inputs: Vec<_> = export
        .users
        .iter()
        .zip(&plaintexts)
        .map(|(user, plaintext)| PasswordUserInput {
            username: &user.username,
            password: plaintext,
        })
        .collect();
    PasswordDatabase::create_users_json(&inputs).map_err(CredentialMigrationError::Provisioning)
}
